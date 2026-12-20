//! 内建函数名单的单一来源（single source of truth）。
//!
//! 这里只登记每个内建的「名字 / 元数 / 参数类型 / 返回类型 / C 符号名 / 一句话说明」；
//! 各内建的实现函数体仍留在 `interp.rs`（解释档）、`checker.rs`（类型判定的
//! 特判分支）、`codegen.rs`（C 符号映射）原位，本表不搬迁实现。
//!
//! 三个消费方都从本表读：
//! - checker：`check_builtin` 的「这是不是内建」判定与通用元数/类型校验；
//! - interp：`is_builtin` 的「这是不是内建」判定；
//! - codegen / jit：C 符号名与自由变量分类名单均由本表派生，不手抄第二份；
//! - LSP：补全展示与重命名拒绝清单（经 `checker::builtin_names()` 派生）。
//!
//! 注意：`clock` 这类名字走 `extern fn` FFI 路径，不属于内建表，不要并入。

/// 内建参数 / 返回值的静态类型约束。
///
/// 表内只登记类型检查器可静态判定的部分；运行时再做集合元素一致性等校验的
/// （如 `len` 接受数组/映射/字符串/通道、`push` 要求数组元素可赋值）保持
/// `Any`，特判逻辑留在 checker / interp 原位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinTy {
    /// 任意静态类型，不做静态约束
    Any,
    Int,
    Float,
    Bool,
    Str,
    /// `string[]`（如 `get_args` 的返回值）
    ArrayStr,
    Void,
}

/// 一条内建签名登记。
#[derive(Debug, Clone, Copy)]
pub struct BuiltinSig {
    /// 调用名（必须是合法标识符，全局唯一，非空）
    pub name: &'static str,
    /// 最少参数个数
    pub min_args: usize,
    /// 最多参数个数；`usize::MAX` 表示任意个（可变参，如 `print`）
    pub max_args: usize,
    /// 静态可判定的参数类型；特判/任意参数用 `BuiltinTy::Any`
    pub params: &'static [BuiltinTy],
    /// 返回类型
    pub ret: BuiltinTy,
    /// C 后端生成代码时调用的原生符号名（`lm_` 前缀）；JIT / 解释档不走此名
    pub c_name: &'static str,
    /// 一句话说明（LSP 展示 / 文档用）
    pub doc: &'static str,
}

/// 全部内建函数，按名字字典序排列。
///
/// 新增内建时：先在本表加一条（含 `c_name`），再在 `checker::check_builtin`、
/// `Interp::call_builtin`、`rt.rs` 的 C 实现补对应代码；
/// `tests/builtins_table.rs` 的一致性测试会拦住「只加表不实现」或「实现了没进表」。
pub const BUILTINS: &[BuiltinSig] = &[
    BuiltinSig {
        name: "char_at",
        min_args: 2,
        max_args: 2,
        params: &[BuiltinTy::Str, BuiltinTy::Int],
        ret: BuiltinTy::Int,
        c_name: "lm_char_at",
        doc: "返回字符串下标处字节的整数值（越界报错）",
    },
    BuiltinSig {
        name: "chr",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Int],
        ret: BuiltinTy::Str,
        c_name: "lm_chr",
        doc: "把整数低 8 位转成单字节字符串",
    },
    BuiltinSig {
        name: "clear_error",
        min_args: 0,
        max_args: 0,
        params: &[],
        ret: BuiltinTy::Void,
        c_name: "lm_clear_error",
        doc: "清空错误槽",
    },
    BuiltinSig {
        name: "cpu_count",
        min_args: 0,
        max_args: 0,
        params: &[],
        ret: BuiltinTy::Int,
        c_name: "lm_cpu_count",
        doc: "返回可用逻辑 CPU 核数",
    },
    BuiltinSig {
        name: "env",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Str,
        c_name: "lm_env",
        doc: "读环境变量，未设置时返回空串",
    },
    BuiltinSig {
        name: "error",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Void,
        c_name: "lm_error",
        doc: "用给定字符串抛出运行时错误",
    },
    BuiltinSig {
        name: "exec",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Str,
        c_name: "lm_exec",
        doc: "经 sh -c 执行命令，返回标准输出",
    },
    BuiltinSig {
        name: "exit",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Int],
        ret: BuiltinTy::Void,
        c_name: "lm_exit",
        doc: "以给定退出码终止进程",
    },
    BuiltinSig {
        name: "file_exists",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Bool,
        c_name: "lm_file_exists",
        doc: "stat 路径成功即返回 true（文件/目录/符号链接目标都算），不经过 shell",
    },
    BuiltinSig {
        name: "find",
        min_args: 2,
        max_args: 2,
        params: &[BuiltinTy::Str, BuiltinTy::Str],
        ret: BuiltinTy::Int,
        c_name: "lm_find",
        doc: "在字符串中查找子串，返回首个下标，未找到返回 -1",
    },
    BuiltinSig {
        name: "get_args",
        min_args: 0,
        max_args: 0,
        params: &[],
        ret: BuiltinTy::ArrayStr,
        c_name: "lm_get_args",
        doc: "返回命令行参数数组",
    },
    BuiltinSig {
        name: "has_error",
        min_args: 0,
        max_args: 0,
        params: &[],
        ret: BuiltinTy::Int,
        c_name: "lm_has_error",
        doc: "错误槽非空返回 1，否则返回 0",
    },
    BuiltinSig {
        name: "io_error_code",
        min_args: 0,
        max_args: 0,
        params: &[],
        ret: BuiltinTy::Int,
        c_name: "lm_io_error_code",
        doc: "返回上次非致命 I/O 失败的原因码：0 无错误，2 不存在，13 权限不足，21 是目录，1 其他失败",
    },
    BuiltinSig {
        name: "last_error",
        min_args: 0,
        max_args: 0,
        params: &[],
        ret: BuiltinTy::Str,
        c_name: "lm_last_error",
        doc: "返回错误槽内容，未出错返回空串",
    },
    BuiltinSig {
        name: "len",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Any],
        ret: BuiltinTy::Int,
        c_name: "lm_len",
        doc: "返回数组 / 映射 / 字符串 / 通道的长度",
    },
    BuiltinSig {
        name: "ord",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Int,
        c_name: "lm_ord",
        doc: "返回非空字符串首字节的整数值",
    },
    BuiltinSig {
        name: "parse_float",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Float,
        c_name: "lm_parse_float",
        doc: "把字符串解析为浮点数，失败返回 0",
    },
    BuiltinSig {
        name: "parse_int",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Int,
        c_name: "lm_parse_int",
        doc: "把字符串解析为整数，失败返回 0",
    },
    BuiltinSig {
        name: "print",
        min_args: 0,
        max_args: usize::MAX,
        params: &[],
        ret: BuiltinTy::Void,
        c_name: "lm_print",
        doc: "打印任意个数的值，以制表符分隔，末尾换行",
    },
    BuiltinSig {
        name: "push",
        min_args: 2,
        max_args: 2,
        params: &[BuiltinTy::Any, BuiltinTy::Any],
        ret: BuiltinTy::Void,
        c_name: "lm_push",
        doc: "向数组末尾追加一个元素",
    },
    BuiltinSig {
        name: "read_file",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Str,
        c_name: "lm_read_file",
        doc: "读取整个文件为字符串",
    },
    BuiltinSig {
        name: "read_file_ok",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Str,
        c_name: "lm_read_file_ok",
        doc: "读取整个文件为字符串；失败返回空串并把原因写入错误槽",
    },
    BuiltinSig {
        name: "run",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Str,
        c_name: "lm_run",
        doc: "经 sh -c 执行命令，返回退出码（检查器按字符串口径登记）",
    },
    BuiltinSig {
        name: "set_error",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Str],
        ret: BuiltinTy::Void,
        c_name: "lm_set_error",
        doc: "把字符串写入错误槽",
    },
    BuiltinSig {
        name: "substr",
        min_args: 3,
        max_args: 3,
        params: &[BuiltinTy::Str, BuiltinTy::Int, BuiltinTy::Int],
        ret: BuiltinTy::Str,
        c_name: "lm_substr",
        doc: "取字符串 [lo, hi) 区间子串（下标取非负并截断到长度）",
    },
    BuiltinSig {
        name: "time_ms",
        min_args: 0,
        max_args: 0,
        params: &[],
        ret: BuiltinTy::Int,
        c_name: "lm_time_ms",
        doc: "返回 Unix 纪元以来的墙钟毫秒数",
    },
    BuiltinSig {
        name: "to_string",
        min_args: 1,
        max_args: 1,
        params: &[BuiltinTy::Any],
        ret: BuiltinTy::Str,
        c_name: "lm_to_string",
        doc: "把任意值转成字符串表示",
    },
    BuiltinSig {
        name: "write_file",
        min_args: 2,
        max_args: 2,
        params: &[BuiltinTy::Str, BuiltinTy::Str],
        ret: BuiltinTy::Void,
        c_name: "lm_write_file",
        doc: "把字符串内容写入文件（覆盖）",
    },
    BuiltinSig {
        name: "write_file_ok",
        min_args: 2,
        max_args: 2,
        params: &[BuiltinTy::Str, BuiltinTy::Str],
        ret: BuiltinTy::Bool,
        c_name: "lm_write_file_ok",
        doc: "把字符串内容写入文件（覆盖）；成功返回 true，失败返回 false 并把原因写入错误槽",
    },
];

/// 由表派生的名字数组：与 `BUILTINS` 一一对应，不手抄第二份。
const fn names_array() -> [&'static str; BUILTINS.len()] {
    let mut arr = [""; BUILTINS.len()];
    let mut i = 0;
    while i < BUILTINS.len() {
        arr[i] = BUILTINS[i].name;
        i += 1;
    }
    arr
}

static NAMES: [&'static str; BUILTINS.len()] = names_array();

/// 按名字查表；未登记返回 `None`。
pub fn find(name: &str) -> Option<&'static BuiltinSig> {
    BUILTINS.iter().find(|s| s.name == name)
}

/// 这是不是内建函数（解释档 / LSP 共用的判定入口）。
pub fn is_builtin(name: &str) -> bool {
    find(name).is_some()
}

/// 全部内建名字（按表内顺序，即字典序）。
pub fn names() -> &'static [&'static str] {
    &NAMES
}
