//! Lumen 编译器驱动。
//!
//!   lumen run   <file.lm> [-- args…]   解释执行
//!   lumen check <file.lm>              仅语法检查
//!   lumen parse <file.lm>              只跑词法+语法，打印顶层项数
//!   lumen version

use std::process::ExitCode;

// 版本号只认 `Cargo.toml`（`lumen::VERSION` 由 `env!("CARGO_PKG_VERSION")` 提供），
// 这里不再留第二份硬编码——v0.8.0 / v0.9.0 两次都因为这里没跟着改而报旧版本号。
use lumen::VERSION;

fn usage() {
    eprintln!("Lumen 编译器 {}\n", VERSION);
    eprintln!("用法:");
    eprintln!("  lumen run   <file.lm> [-- args…]   解释执行");
    eprintln!("  lumen build <file.lm> -o <exe>     编译为原生可执行文件");
    eprintln!("  lumen tokens <file.lm>             打印 token 流（供自举对照）");
    eprintln!("  lumen check <file.lm>              语法检查");
    eprintln!("  lumen parse <file.lm>              只做词法+语法分析");
    eprintln!("  lumen fmt   [<file.lm>…] [--check]  规范化缩进与空行（不给文件则按 lumen.toml 的源）");
    eprintln!("  lumen lsp                         启动语言服务器（stdio）");
    eprintln!("  lumen new <name>                  脚手架：新建一个 Lumen 工程目录");
    eprintln!("  lumen version");
    eprintln!("\n有 lumen.toml 时，build/run/fmt 可以省略文件名：");
    eprintln!("  lumen build                       读 [build] entry/sources，产物名取 [build] out");
}

/// 把实例层报错里的内部 mangle 名（如 `add1__string`）替换回用户可见写法（`add1<string>`）。
/// 只动报错文案，不改判定逻辑；反查不到的 mangle 名原样保留。
fn friendly_errs(
    errs: Vec<lumen::checker::CkError>,
    friendly: &std::collections::HashMap<String, String>,
) -> Vec<lumen::checker::CkError> {
    let mut names: Vec<(&String, &String)> = friendly.iter().collect();
    names.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    errs.into_iter()
        .map(|mut e| {
            for (mangled, disp) in &names {
                if e.msg.contains(mangled.as_str()) {
                    e.msg = e.msg.replace(mangled.as_str(), disp.as_str());
                }
            }
            e
        })
        .collect()
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() {
        usage();
        return ExitCode::from(2);
    }
    match argv[0].as_str() {
        "version" | "--version" | "-v" => {
            println!("lumen {}", VERSION);
            ExitCode::SUCCESS
        }
        "help" | "--help" | "-h" => {
            usage();
            ExitCode::SUCCESS
        }
        "lsp" => return ExitCode::from(lumen::lsp::serve() as u8),
        "new" => return cmd_new(&argv),
        cmd @ ("run" | "check" | "parse" | "build" | "tokens" | "items" | "fmt") => {
            // fmt / build / run 允许省略文件名（改从 lumen.toml 取）
            if argv.len() < 2 && !matches!(cmd, "fmt" | "build" | "run") {
                eprintln!("{} 需要一个 .lm 文件", cmd);
                return ExitCode::from(2);
            }
            let mut inputs = collect_inputs(&argv);
            // 没有文件名时尝试 lumen.toml（build / run / fmt 三个命令受益）
            let mut manifest: Option<lumen::toml::Manifest> = None;
            let mut dep_roots: Vec<std::path::PathBuf> = Vec::new();
            if inputs.is_empty() {
                if let Some(mf) = lumen::toml::find(".") {
                    match lumen::toml::load(&mf) {
                        Ok(m) => {
                            match m.resolved_deps_transitive() {
                                Ok(deps) => {
                                    dep_roots = deps.into_iter().map(|(_, p)| p).collect();
                                }
                                Err(e) => {
                                    eprintln!("{}", e);
                                    return ExitCode::from(1);
                                }
                            }
                            if let Some(e) = &m.entry {
                                inputs.push(e.clone());
                            }
                            for src in &m.sources {
                                if !inputs.contains(src) {
                                    inputs.push(src.clone());
                                }
                            }
                            manifest = Some(m);
                        }
                        Err(e) => {
                            eprintln!("{}", e);
                            return ExitCode::from(1);
                        }
                    }
                }
            }
            if cmd == "fmt" {
                return do_fmt(&inputs, &argv);
            }
            if inputs.is_empty() {
                eprintln!("{} 需要至少一个 .lm 文件（或在当前目录放一个 lumen.toml）", cmd);
                return ExitCode::from(2);
            }
            let path = inputs[0].clone();
            // `--` 之后是程序自己的参数
            let prog_args: Vec<String> = if cmd == "run" {
                match argv.iter().position(|a| a == "--") {
                    Some(i) => argv[i + 1..].to_vec(),
                    None => Vec::new(),
                }
            } else {
                Vec::new()
            };

            // parse 只做语法层：不展开 import（grammar-tests 里有指向不存在文件的用例）
            if cmd == "parse" {
                for f in &inputs {
                    let src = match std::fs::read_to_string(f) {
                        Ok(s) => s,
                        Err(e) => {
                            eprintln!("无法读取 {}: {}", f, e);
                            return ExitCode::from(2);
                        }
                    };
                    match lumen::parse_program(&src) {
                        Ok(p) => {
                            println!(
                                "{}: ok（{} 个顶层项，{} 条 import）",
                                f,
                                p.items.len(),
                                p.imports.len()
                            )
                        }
                        Err(e) => {
                            eprintln!(
                                "{}:{}:{}: error[{}]: {}",
                                f, e.pos.line, e.pos.col, e.code, e.msg
                            );
                            return ExitCode::from(1);
                        }
                    }
                }
                return ExitCode::SUCCESS;
            }

            let prog = match load_program(&inputs, &dep_roots) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("{}", e);
                    return ExitCode::from(1);
                }
            };

            if cmd == "items" {
                println!("items: {}", prog.items.len());
                for it in &prog.items {
                    match it {
                        lumen::ast::Item::Func(f) => println!(
                            "func {} params={} ret={} stats={} kinds={}",
                            f.name,
                            f.params.len(),
                            ty_name(&f.ret),
                            f.body.stats.len(),
                            stat_kinds(&f.body)
                        ),
                        lumen::ast::Item::Extern(e) => println!(
                            "extern {} params={} ret={}",
                            e.name,
                            e.params.len(),
                            ty_name(&e.ret)
                        ),
                        lumen::ast::Item::Struct(s) => {
                            println!("struct {} fields={}", s.name, s.fields.len())
                        }
                    }
                }
                return ExitCode::SUCCESS;
            }

            if cmd == "tokens" {
                // 与自举版同格式，便于逐行 diff。多文件时只看入口文件。
                let src = match std::fs::read_to_string(&path) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("无法读取 {}: {}", path, e);
                        return ExitCode::from(2);
                    }
                };
                let toks = match lumen::lexer::lex(&src) {
                    Ok(t) => t,
                    Err(e) => {
                        eprintln!("{}:{}:{}: error[{}]: {}", path, e.pos.line, e.pos.col, e.code, e.msg);
                        return ExitCode::from(1);
                    }
                };
                println!("tokens: {}", toks.len().saturating_sub(1));
                for t in &toks {
                    let (k, text) = match &t.tok {
                        lumen::token::Tok::Eof => (0, "<eof>".to_string()),
                        lumen::token::Tok::Name(n) => (1, n.clone()),
                        lumen::token::Tok::Int(i) => (2, i.to_string()),
                        lumen::token::Tok::Float(f) => (3, format!("{:?}", f)),
                        lumen::token::Tok::Str(b) => {
                            (4, String::from_utf8_lossy(b).to_string())
                        }
                        lumen::token::Tok::Sym(s) => (5, s.text().to_string()),
                        lumen::token::Tok::Kw(k) => (6, k.text().to_string()),
                    };
                    println!("{}:{}  k={}  [{}]", t.pos.line, t.pos.col, k, text);
                }
                return ExitCode::SUCCESS;
            }

            if cmd == "build" {
                if std::env::var("LUMEN_NO_CHECK").is_err() {
                    let errs = lumen::checker::check(&prog);
                    if !errs.is_empty() {
                        for e in &errs {
                            eprintln!("{}: {}", path, e);
                        }
                        eprintln!(
                            "{}: {} 个类型错误，编译中止（LUMEN_NO_CHECK=1 可跳过）",
                            path,
                            errs.len()
                        );
                        return ExitCode::from(1);
                    }
                }
                // G2/G3 单态化：按调用点实参类型克隆泛型函数体 / 结构体描述符；实例层补查。
                let (mono, _, friendly) = match lumen::mono::monomorphize_with_map(&prog) {
                    Ok(p) => p,
                    Err(errs) => {
                        for e in &errs {
                            eprintln!("{}: {}", path, e);
                        }
                        eprintln!("{}: {} 个泛型实例化错误，编译中止", path, errs.len());
                        return ExitCode::from(1);
                    }
                };
                if std::env::var("LUMEN_NO_CHECK").is_err() {
                    let errs = friendly_errs(lumen::checker::check(&mono), &friendly);
                    if !errs.is_empty() {
                        for e in &errs {
                            eprintln!("{}: {}", path, e);
                        }
                        eprintln!(
                            "{}: {} 个类型错误（泛型实例化后），编译中止",
                            path,
                            errs.len()
                        );
                        return ExitCode::from(1);
                    }
                }
                let defout = manifest
                    .as_ref()
                    .and_then(|m| m.out.clone())
                    .or_else(|| manifest.as_ref().map(|m| m.name.clone()));
                // lumen.toml 里的 safe = true 等价于命令行 --safe
                let mut argv2 = argv.clone();
                if manifest.as_ref().map(|m| m.safe).unwrap_or(false)
                    && !argv2.iter().any(|a| a == "--safe")
                {
                    argv2.push("--safe".into());
                }
                return build(&path, &mono, &argv2, defout.as_deref());
            }

            match cmd {
                "parse" => {
                    println!("{}: ok（{} 个顶层项）", path, prog.items.len());
                    ExitCode::SUCCESS
                }
                "check" => {
                    let errs = lumen::checker::check(&prog);
                    if errs.is_empty() {
                        println!("{}: ok（类型检查通过）", path);
                        ExitCode::SUCCESS
                    } else {
                        for e in &errs {
                            eprintln!("{}: {}", path, e);
                        }
                        eprintln!("{}: {} 个类型错误", path, errs.len());
                        ExitCode::from(1)
                    }
                }
                _ => {
                    // 解释执行兜底路径沿用 G2 口径：原型层检查不在解释前强制中止
                    // （内建类型不符文案三档回归网依赖解释档走到运行时再报错）；
                    // 类型错误口径以 `lumen check` / `lumen build` 为准。
                    // 唯一例外：`spawn` 目标必须是顶层函数——这一条在解释档 / JIT 档
                    // 也要执行前拦下，与 check / build 同一条 E3013；窄检查只过这一项，
                    // 不把整条类型检查器塞进 run 路径。
                    let spawn_errs = lumen::checker::check_spawn_targets(&prog);
                    if !spawn_errs.is_empty() {
                        for e in &spawn_errs {
                            eprintln!("{}: {}", path, e);
                        }
                        eprintln!(
                            "{}: {} 个类型错误，编译中止（LUMEN_NO_CHECK=1 可跳过）",
                            path,
                            spawn_errs.len()
                        );
                        return ExitCode::from(1);
                    }
                    let mono = match lumen::mono::monomorphize_with_map(&prog) {
                    Ok((p, n, friendly)) => (p, n, friendly),
                    Err(errs) => {
                        for e in &errs {
                            eprintln!("{}: {}", path, e);
                        }
                        eprintln!("{}: {} 个泛型实例化错误", path, errs.len());
                        return ExitCode::from(1);
                    }
                };
                if mono.1 > 0 {
                    let errs = friendly_errs(lumen::checker::check(&mono.0), &mono.2);
                    if !errs.is_empty() {
                        for e in &errs {
                            eprintln!("{}: {}", path, e);
                        }
                        eprintln!("{}: {} 个类型错误（泛型实例化后）", path, errs.len());
                        return ExitCode::from(1);
                    }
                }
                std::panic::catch_unwind(|| lumen::run_program(&mono.0, prog_args))
                    .map(|r| match r {
                        Ok(code) => ExitCode::from((code & 0xff) as u8),
                        Err(e) => {
                            eprintln!("{}", e);
                            ExitCode::from(1)
                        }
                    })
                    .unwrap_or_else(|_| {
                        eprintln!("lumen runtime error: 内部错误（执行引擎 panic）");
                        ExitCode::from(70)
                    })
                }
            }
        }
        other => {
            eprintln!("未知子命令 `{}`", other);
            usage();
            ExitCode::from(2)
        }
    }
}
/// 校验脚手架工程名：非空，且不含路径分隔符与空白字符。
fn valid_project_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    !name.chars().any(|c| matches!(c, '/' | '\\' | ' ' | '\t' | '\n' | '\r' | '\0'))
}

/// `lumen new <name>`：在当前目录下生成一个最小 Lumen 工程。
fn cmd_new(argv: &[String]) -> ExitCode {
    let name = match argv.get(1) {
        Some(n) => n.as_str(),
        None => {
            eprintln!("new 需要一个工程名：lumen new <name>");
            return ExitCode::from(2);
        }
    };
    if !valid_project_name(name) {
        eprintln!("非法工程名 `{}`：不能包含路径分隔符（/、\\）或空白字符", name);
        return ExitCode::from(2);
    }
    let dir = std::path::PathBuf::from(name);
    if dir.exists() {
        eprintln!("目录 `{}` 已存在，拒绝覆盖", dir.display());
        return ExitCode::from(1);
    }
    let src = dir.join("src");
    if let Err(e) = std::fs::create_dir_all(&src) {
        eprintln!("创建 {} 失败: {}", src.display(), e);
        return ExitCode::from(1);
    }
    let toml = format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\n\n[build]\nentry = \"src/main.lm\"\nout = \"{}\"\n",
        name, name
    );
    let main_lm = format!(
        "function main(): int\n  print(\"hello from {}\");\n  return 0\nend\n",
        name
    );
    let gitignore = format!("{}\n.lumen-build/\n", name);
    let targets: [(&std::path::PathBuf, &str); 3] = [
        (&dir.join("lumen.toml"), &toml),
        (&src.join("main.lm"), &main_lm),
        (&dir.join(".gitignore"), &gitignore),
    ];
    for (p, content) in targets {
        if let Err(e) = std::fs::write(p, content) {
            eprintln!("写 {} 失败: {}", p.display(), e);
            return ExitCode::from(1);
        }
    }
    println!("已创建工程 `{}`：", name);
    println!("  {}/lumen.toml", name);
    println!("  {}/src/main.lm", name);
    println!("  {}/.gitignore", name);
    println!("进入目录后运行：lumen build && ./{}", name);
    ExitCode::SUCCESS
}

/// 从 argv 里挑出输入文件：跳过选项本身与 `-o` 的取值，`--` 之后是程序参数。
/// `lumen fmt`：默认原地重写，--check 只报需要改的文件
fn do_fmt(inputs: &[String], argv: &[String]) -> ExitCode {
    let check_only = argv.iter().any(|a| a == "--check");
    let mut files: Vec<String> = inputs.to_vec();
    if files.is_empty() {
        // 没给文件也没 manifest：把当前目录的 .lm 全扫一遍（浅层，不递归）
        if let Ok(rd) = std::fs::read_dir(".") {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "lm").unwrap_or(false) {
                    files.push(p.to_string_lossy().to_string());
                }
            }
            files.sort();
        }
    }
    if files.is_empty() {
        eprintln!("fmt: 没有可格式化的 .lm 文件");
        return ExitCode::from(2);
    }
    let mut dirty = 0;
    // 词法 / 语法坏掉的文件：逐个报错、原样不写回；多文件时好文件照常处理，
    // 只要有一个坏文件，整体 exit 1。
    let mut failed = false;
    for f in &files {
        let src = match std::fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{}: 读不到（{}）", f, e);
                return ExitCode::from(2);
            }
        };
        let out = match lumen::fmt::format_src_strict(&src, f) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("{}", e);
                failed = true;
                continue;
            }
        };
        if out == src {
            println!("{}: 已是规范格式", f);
            continue;
        }
        dirty += 1;
        if check_only {
            println!("{}: 需要格式化", f);
        } else {
            if let Err(e) = std::fs::write(f, &out) {
                eprintln!("{}: 写回失败（{}）", f, e);
                return ExitCode::from(1);
            }
            println!("{}: 已格式化", f);
        }
    }
    if check_only && dirty > 0 {
        return ExitCode::from(1);
    }
    if failed {
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn collect_inputs(argv: &[String]) -> Vec<String> {
    let mut v = Vec::new();
    let mut i = 1;
    while i < argv.len() {
        let a = &argv[i];
        if a == "--" {
            break;
        }
        if a == "-o" {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        v.push(a.clone());
        i += 1;
    }
    v
}

/// 读入所有输入文件，递归展开 import，合并成一个编译单元。
fn load_program(
    files: &[String],
    dep_roots: &[std::path::PathBuf],
) -> Result<lumen::Program, String> {
    lumen::loader::load_with_deps(files, dep_roots)
}

/// 找出可用的 C 编译器
fn find_cc() -> Option<String> {
    if let Ok(c) = std::env::var("LUMEN_CC") {
        if !c.is_empty() {
            return Some(c);
        }
    }
    for c in ["cc", "gcc", "clang"] {
        if std::process::Command::new(c)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Some(c.to_string());
        }
    }
    None
}

fn write_if_changed(path: &std::path::Path, content: &str) -> Result<bool, String> {
    if let Ok(old) = std::fs::read_to_string(path) {
        if old == content {
            return Ok(false);
        }
    }
    std::fs::write(path, content).map_err(|e| format!("写 {} 失败: {}", path.display(), e))?;
    Ok(true)
}

fn run_cmd(cc: &str, args: &[&str], verbose: bool) -> Result<bool, String> {
    if verbose {
        eprintln!("  {} {}", cc, args.join(" "));
    }
    match std::process::Command::new(cc).args(args).status() {
        Ok(s) => Ok(s.success()),
        Err(e) => Err(format!("调用 {} 失败: {}", cc, e)),
    }
}

fn build(
    path: &str,
    prog: &lumen::Program,
    argv: &[String],
    default_out: Option<&str>,
) -> ExitCode {
    let out = match argv.iter().position(|a| a == "-o").and_then(|i| argv.get(i + 1)) {
        Some(o) => o.clone(),
        None => match default_out {
            Some(o) => o.to_string(),
            None => {
                eprintln!("build 需要 -o <输出文件>（或在 lumen.toml 里配 [build] out）");
                return ExitCode::from(2);
            }
        },
    };
    let keep_c = argv.iter().any(|a| a == "--emit-c");
    let safe = argv.iter().any(|a| a == "--safe");
    let legacy = argv.iter().any(|a| a == "--legacy");
    let verbose = argv.iter().any(|a| a == "--verbose");
    let force = argv.iter().any(|a| a == "--force");

    let stem = std::path::Path::new(&out)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "a".into());
    let dir = std::path::PathBuf::from(format!(".lumen-build/{}", stem));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("创建构建目录失败 {}: {}", dir.display(), e);
        return ExitCode::from(1);
    }

    let cc = match find_cc() {
        Some(c) => c,
        None => {
            eprintln!("找不到 C 编译器（试过 cc / gcc / clang，可设 LUMEN_CC）");
            return ExitCode::from(2);
        }
    };

    // 运行时：胖头 + 瘦 .o
    let split = lumen::rt::split_rt();
    // 运行时内容的哈希：进入模块 .o 缓存键（头里的 static inline 内建是编进各模块 .o 的）
    let rt_hash = lumen::manifest::content_hash(&format!("{}\n##BODY##\n{}", split.header, split.body));
    let hdr = dir.join("lm_rt.h");
    let rtc = dir.join("rt.c");
    let rto = dir.join("rt.o");
    match (write_if_changed(&hdr, &split.header), write_if_changed(&rtc, &split.body)) {
        (Ok(h), Ok(b)) => {
            if h || b || force || !rto.exists() {
                let mut args: Vec<&str> = vec![
                    "-std=c11", "-O2", "-march=native", "-ftree-vectorize", "-w", "-pthread", "-c",
                ];
                let rtc_s = rtc.to_string_lossy().to_string();
                let rto_s = rto.to_string_lossy().to_string();
                args.extend_from_slice(&[&rtc_s, "-o", &rto_s]);
                match run_cmd(&cc, &args, verbose) {
                    Ok(true) => {}
                    Ok(false) => {
                        eprintln!("运行时 rt.c 编译失败");
                        return ExitCode::from(1);
                    }
                    Err(e) => {
                        eprintln!("{}", e);
                        return ExitCode::from(2);
                    }
                }
            }
        }
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("{}", e);
            return ExitCode::from(1);
        }
    }

    // 单 TU 路径：--legacy 或 --emit-c（后者用户要一份能直接看的 C）
    let single = legacy || keep_c;
    let mut objects: Vec<std::path::PathBuf> = vec![rto.clone()];
    let mut cfiles: Vec<std::path::PathBuf> = Vec::new();

    if single {
        // codegen 模式：--legacy 走 generate（boxed），其余（含 --emit-c）走 generate_fast。
        // 模式是缓存键的一部分：两种 codegen 产物不同，绝不能共用一份 .o 缓存槽。
        let mode = if legacy {
            lumen::manifest::SingleMode::Legacy
        } else {
            lumen::manifest::SingleMode::Fast
        };
        let csrc = match if legacy {
            lumen::codegen::generate(prog)
        } else {
            lumen::codegen::generate_fast(prog)
        } {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{}: error: {}", path, e);
                return ExitCode::from(1);
            }
        };
        // 实际编译的 .c 始终放在构建目录（与 lm_rt.h 同目录，quoted include 可解析）；
        // --emit-c 再镜像一份用户可见的 <stem>.c 留在工程目录。
        let cfile = dir.join("main.c");
        if let Err(e) = write_if_changed(&cfile, &csrc) {
            eprintln!("{}", e);
            return ExitCode::from(1);
        }
        if keep_c {
            let user_c = std::path::PathBuf::from(format!("{}.c", stem));
            if let Err(e) = write_if_changed(&user_c, &csrc) {
                eprintln!("{}", e);
                return ExitCode::from(1);
            }
        }
        let obj = dir.join("main.o");
        let obj_name = "main.o".to_string();

        // 入口源码内容哈希：优先用入口文件原文；读不到时退回已生成的 C 文本。
        // 拿不到任何源码时保守判未命中，宁可多编不许错编。
        let entry_src = std::fs::read_to_string(path).unwrap_or_else(|_| csrc.clone());
        let hash = lumen::manifest::content_hash(&entry_src);

        let mut cargs: Vec<&str> = vec![
            "-std=c11", "-O2", "-march=native", "-ftree-vectorize", "-w", "-pthread",
        ];
        if !safe {
            cargs.push("-DLM_NO_BOUNDS");
        }
        let cargs_s = cargs.join(" ");

        let manifest_path = dir.join("manifest.json");
        let mut cache = lumen::manifest::load(&manifest_path).unwrap_or_default();

        // 命中条件（与多段路径同口径）：
        // --force 未置位、.o 存在、源码哈希 / 运行时哈希 / cc 名 / cc 参数 / codegen 模式全一致。
        let hit = !force
            && !entry_src.is_empty()
            && obj.exists()
            && match &cache.single {
                Some(e) => {
                    e.mode == mode
                        && e.file == path
                        && e.hash == hash
                        && e.rt_hash == rt_hash
                        && e.cc == cc
                        && e.cargs == cargs_s
                        && e.obj == obj_name
                }
                None => false,
            };

        if hit {
            if verbose {
                eprintln!("  单 TU 缓存命中（{}）", mode.as_str());
            }
        } else {
            let mut args: Vec<&str> = cargs.clone();
            args.push("-c");
            let cs = cfile.to_string_lossy().to_string();
            let os = obj.to_string_lossy().to_string();
            args.extend_from_slice(&[&cs, "-o", &os]);
            match run_cmd(&cc, &args, verbose) {
                Ok(true) => {}
                Ok(false) => {
                    eprintln!("C 编译失败（{}）", cc);
                    return ExitCode::from(1);
                }
                Err(e) => {
                    eprintln!("{}", e);
                    return ExitCode::from(2);
                }
            }
            if verbose {
                eprintln!("  单 TU 已重编（{}）", mode.as_str());
            }
        }

        // 回写 manifest：cc / rt_hash / single 条目。多段条目本次不涉及，清空。
        cache.cc = cc.clone();
        cache.rt_hash = rt_hash.clone();
        cache.modules = Vec::new();
        cache.single = Some(lumen::manifest::SingleEntry {
            mode,
            file: path.to_string(),
            hash,
            rt_hash: rt_hash.clone(),
            cc: cc.clone(),
            cargs: cargs_s,
            obj: obj_name,
        });
        if let Err(e) = lumen::manifest::save(&manifest_path, &cache) {
            eprintln!("{}", e);
            return ExitCode::from(1);
        }

        objects.push(obj);
    } else {
        // 分模块：每个源文件一份 .c/.o，manifest 内容哈希命中就跳过 cc
        if prog.segments.is_empty() {
            eprintln!("{}: 内部错误：没有源文件分段信息", path);
            return ExitCode::from(1);
        }
        let manifest_path = dir.join("manifest.json");
        let mut cache = lumen::manifest::load(&manifest_path).unwrap_or_default();
        let by_file: std::collections::HashMap<String, lumen::manifest::ModuleEntry> = cache
            .modules
            .iter()
            .cloned()
            .map(|e| (e.file.clone(), e))
            .collect();
        let mut rebuilt: Vec<lumen::manifest::ModuleEntry> = Vec::new();

        let mut built = 0;
        let mut skipped = 0;
        for (idx, seg) in prog.segments.iter().enumerate() {
            let set: std::collections::HashSet<String> = seg.funcs.iter().cloned().collect();
            let csrc = match lumen::codegen::generate_fast_module_owning(
                prog,
                Some(&set),
                seg.is_entry,
                Some(&seg.structs),
                // extern 包装只由第一个模块产出（一份定义），其余模块只留原型声明
                idx == 0,
            ) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{}: error: {}", seg.file, e);
                    return ExitCode::from(1);
                }
            };
            let base = format!("m{:02}", idx);
            let cfile = dir.join(format!("{}.c", base));
            let obj_name = format!("{}.o", base);
            let obj = dir.join(&obj_name);
            if let Err(e) = write_if_changed(&cfile, &csrc) {
                eprintln!("{}", e);
                return ExitCode::from(1);
            }
            let hash = lumen::manifest::content_hash(&seg.source);
            let mut cargs: Vec<&str> = vec![
                "-std=c11", "-O2", "-march=native", "-ftree-vectorize", "-w", "-pthread",
            ];
            if !safe {
                cargs.push("-DLM_NO_BOUNDS");
            }
            let cargs_s = cargs.join(" ");
            // 命中条件：--force 未置位、.o 存在、源码哈希/目标名/cc 参数/cc 名全一致。
            // 拿不到源码内容（source 为空）时保守判未命中，宁可多编不许错编。
            let hit = !force
                && !seg.source.is_empty()
                && obj.exists()
                && match by_file.get(&seg.file) {
                    Some(e) => {
                        e.hash == hash
                            && e.obj == obj_name
                            && e.cargs == cargs_s
                            && cache.cc == cc
                            && cache.rt_hash == rt_hash
                    }
                    None => false,
                };
            if hit {
                skipped += 1;
            } else {
                let mut args: Vec<&str> = cargs.clone();
                args.push("-c");
                let cs = cfile.to_string_lossy().to_string();
                let os = obj.to_string_lossy().to_string();
                args.extend_from_slice(&[&cs, "-o", &os]);
                match run_cmd(&cc, &args, verbose) {
                    Ok(true) => built += 1,
                    Ok(false) => {
                        eprintln!("{} 编译失败", seg.file);
                        return ExitCode::from(1);
                    }
                    Err(e) => {
                        eprintln!("{}", e);
                        return ExitCode::from(2);
                    }
                }
            }
            rebuilt.push(lumen::manifest::ModuleEntry {
                file: seg.file.clone(),
                hash,
                obj: obj_name,
                cargs: cargs_s,
            });
            objects.push(obj);
            cfiles.push(cfile);
        }
        cache.cc = cc.clone();
        cache.rt_hash = rt_hash.clone();
        cache.modules = rebuilt;
        // 多段路径不写单 TU 条目；清掉可能残留的旧单 TU 缓存，避免跨模式脏条目。
        cache.single = None;
        if let Err(e) = lumen::manifest::save(&manifest_path, &cache) {
            eprintln!("{}", e);
            return ExitCode::from(1);
        }
        if verbose {
            eprintln!("  模块 {} 个：重编 {}，命中缓存 {}", prog.segments.len(), built, skipped);
        }
    }

    // 链接
    let mut largs: Vec<String> = objects
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    largs.push("-o".into());
    largs.push(out.clone());
    for extra in ["-lm", "-ldl", "-pthread"] {
        largs.push(extra.into());
    }
    let lref: Vec<&str> = largs.iter().map(|s| s.as_str()).collect();
    if verbose {
        eprintln!("  链接 {} 个目标文件", objects.len());
    }
    match run_cmd(&cc, &lref, verbose) {
        Ok(true) => {
            println!("{}: ok → {}", path, out);
            ExitCode::SUCCESS
        }
        Ok(false) => {
            eprintln!("链接失败（{}）", cc);
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("{}", e);
            ExitCode::from(2)
        }
    }
}

fn ty_name(t: &lumen::ast::Type) -> String {
    use lumen::ast::Type::*;
    match t {
        Int => "int".into(),
        Int32 => "int32".into(),
        Int64 => "int64".into(),
        Float => "float".into(),
        Bool => "bool".into(),
        Str => "string".into(),
        Void => "void".into(),
        Ptr(x) => format!("*{}", ty_name(x)),
        Array(x) => format!("{}[]", ty_name(x)),
        Map(k, v) => format!("map[{},{}]", ty_name(k), ty_name(v)),
        Chan(x) => format!("chan[{}]", ty_name(x)),
        Future(x) => format!("future[{}]", ty_name(x)),
        Shared(x) => format!("shared[{}]", ty_name(x)),
        Fn(args, ret) => format!(
            "fn({})->{}",
            args.iter().map(ty_name).collect::<Vec<_>>().join(","),
            ty_name(ret)
        ),
        Named(n) => n.clone(),
        Inst(n, args) => format!(
            "{}<{}>",
            n,
            args.iter().map(ty_name).collect::<Vec<_>>().join(",")
        ),
    }
}

fn stat_kinds(b: &lumen::ast::Block) -> String {
    use lumen::ast::Stat::*;
    let ks: Vec<String> = b
        .stats
        .iter()
        .map(|s| {
            match s {
                Local { .. } => 31,
                Assign { .. } => 33,
                Call(_) => 34,
                If { .. } => 35,
                While { .. } => 37,
                ForNum { parallel, .. } => {
                    if *parallel {
                        38
                    } else {
                        38
                    }
                }
                ForIn { .. } => 39,
                Return(_) => 40,
                Break => 41,
                Continue => 42,
            }
            .to_string()
        })
        .collect();
    format!("[{}]", ks.join(","))
}
