//! `lumen fmt` 的 if / elseif / else 缩进记账验收（Wave-13 S34）。
//!
//! 口径：`elseif` / `else` 与对应 `if` 同层；分支体相对 `elseif` / `else` 再深一级。
//! 覆盖：三段以上 `elseif` 链、单语句分支、`if` 嵌在 for / while / function 里、
//! `end;` 与 `end` 两种收尾。
//!
//! 断言：
//!   1. 已按规范缩进的代码，fmt 后逐字节不变（`diff_lines == 0`）；
//!   2. 刻意写乱缩进的同一段，格式化后与规范版逐字节相同；
//!   3. `fmt(fmt(x)) == fmt(x)`（幂等）。

/// 包一层可解析的 main 函数，便于把语句片段喂给 formatter。
fn wrap(body: &str) -> String {
    format!("function main(): int\n{}\nend\n", body)
}

/// 规范版：if / elseif / else 链 + 嵌在 for / while 里的内层 if。
fn canonical() -> String {
    let lines = [
        "  local a: int = 1;",
        "  if a < 0 then",
        "    return -1",
        "  elseif a == 0 then",
        "    return 0",
        "  else",
        "    return 1",
        "  end;",
        "  for i = 0, 5 do",
        "    if i % 2 == 0 then",
        "      print(i)",
        "    else",
        "      print(-i)",
        "    end",
        "  end;",
        "  local b: int = 0;",
        "  while b < 3 do",
        "    if b == 1 then",
        "      b = b + 1",
        "    elseif b == 2 then",
        "      b = b + 2",
        "    else",
        "      b = b + 3",
        "    end",
        "  end;",
        "  if false then",
        "    print(\"x\")",
        "  elseif false then",
        "    print(\"y\")",
        "  elseif true then",
        "    print(\"z\")",
        "  else",
        "    print(\"w\")",
        "  end;",
        "  return 0",
    ];
    wrap(&lines.join("\n"))
}

/// 写乱版：`elseif` / `else` 多缩进一级，部分分支体少缩进一级；token 流与规范版一致。
fn messy() -> String {
    let lines = [
        "    local a: int = 1;",
        "    if a < 0 then",
        "      return -1",
        "      elseif a == 0 then",
        "      return 0",
        "      else",
        "      return 1",
        "    end;",
        "    for i = 0, 5 do",
        "      if i % 2 == 0 then",
        "        print(i)",
        "        else",
        "        print(-i)",
        "      end",
        "    end;",
        "    local b: int = 0;",
        "    while b < 3 do",
        "      if b == 1 then",
        "        b = b + 1",
        "        elseif b == 2 then",
        "        b = b + 2",
        "        else",
        "        b = b + 3",
        "      end",
        "    end;",
        "    if false then",
        "      print(\"x\")",
        "      elseif false then",
        "      print(\"y\")",
        "      elseif true then",
        "      print(\"z\")",
        "      else",
        "      print(\"w\")",
        "    end;",
        "    return 0",
    ];
    wrap(&lines.join("\n"))
}

/// 规范版：单语句分支、一行收尾的 if、`end;` / `end` 混排。
fn canonical_single_line() -> String {
    let lines = [
        "  local c: int = 7;",
        "  if c < 0 then return -1 end;",
        "  if c == 0 then",
        "    print(\"zero\")",
        "  else",
        "    print(\"nonzero\")",
        "  end;",
        "  while c > 0 do",
        "    c = c - 1;",
        "    if c == 3 then break end",
        "  end;",
        "  return 0",
    ];
    wrap(&lines.join("\n"))
}

#[test]
fn canonical_is_idempotent_and_clean() {
    let src = canonical();
    assert!(
        lumen::parse_program(&src).is_ok(),
        "规范版本身必须能解析：\n{src}"
    );
    let once = lumen::fmt::format_src(&src);
    assert_eq!(once, src, "规范版被改写：\n{once}");
    assert_eq!(lumen::fmt::diff_lines(&src), 0, "规范版仍被判为需要改动");
    assert_eq!(
        lumen::fmt::format_src(&once),
        once,
        "规范版二次格式化不幂等：\n{once}"
    );

    let src2 = canonical_single_line();
    assert!(lumen::parse_program(&src2).is_ok(), "单语句分支版必须能解析：\n{src2}");
    let once2 = lumen::fmt::format_src(&src2);
    assert_eq!(once2, src2, "单语句分支规范版被改写：\n{once2}");
    assert_eq!(lumen::fmt::diff_lines(&src2), 0);
    assert_eq!(lumen::fmt::format_src(&once2), once2);
}

#[test]
fn messy_indentation_normalizes_to_canonical() {
    assert!(
        lumen::parse_program(&messy()).is_ok(),
        "写乱版本身必须能解析"
    );
    let clean = lumen::fmt::format_src(&canonical());
    let fixed = lumen::fmt::format_src(&messy());
    assert_eq!(fixed, clean, "写乱缩进的代码格式化后与规范版不一致：\n{fixed}");
    assert_eq!(lumen::fmt::diff_lines(&clean), 0);
}

#[test]
fn formatter_idempotent_on_dirty_input() {
    let dirty = messy();
    let once = lumen::fmt::format_src(&dirty);
    let twice = lumen::fmt::format_src(&once);
    assert_eq!(twice, once, "二次格式化后字节不一致：\n{once}");
}

#[test]
fn nested_if_inside_blocks_keeps_sibling_depth() {
    // if 嵌在 function → while → for 三层块内，elseif / else 必须与内层 if 同层，
    // 不得跟着外层块深度走深一级。
    let body = [
        "  local n: int = 0;",
        "  while true do",
        "    for i = 0, 2 do",
        "      if i == 0 then",
        "        n = n + 1",
        "      elseif i == 1 then",
        "        n = n + 2",
        "      else",
        "        n = n + 3",
        "      end",
        "    end;",
        "    break",
        "  end;",
        "  return n",
    ];
    let src = wrap(&body.join("\n"));
    assert!(lumen::parse_program(&src).is_ok(), "三层块用例必须能解析：\n{src}");
    let out = lumen::fmt::format_src(&src);
    assert_eq!(out, src, "三层块内的 if 缩进被改写：\n{out}");
    // 逐行核对：elseif / else 与其上方 if 缩进相同
    let lines: Vec<&str> = out.lines().collect();
    let if_idx = lines
        .iter()
        .position(|l| l.trim_start().starts_with("if i == 0"))
        .expect("找不到内层 if");
    let if_indent = lines[if_idx].len() - lines[if_idx].trim_start().len();
    for k in (if_idx + 1)..lines.len() {
        let t = lines[k].trim_start();
        if t.starts_with("end") {
            break;
        }
        if t.starts_with("elseif") || t.starts_with("else") {
            let ind = lines[k].len() - lines[k].trim_start().len();
            assert_eq!(ind, if_indent, "行 `{}` 未与 if 同层", lines[k]);
        }
    }
}
