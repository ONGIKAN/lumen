#!/usr/bin/env python3
"""把 lexer + parser + codegen 拼成单文件 selfhost/compiler.lm。

- parser.lm 前半（到「摘要输出」之前）：Tok/Node/LP 与全部语法规则
- lexer.lm 的 lex() 及其辅助函数（跳过它自己的 type Tok 与 main）
- codegen_part.lm：代码生成 + 自己的 main
"""
import pathlib

here = pathlib.Path(__file__).parent

parser = (here / "parser.lm").read_text()
head = parser[: parser.index("-- ---------- 摘要输出")].rstrip() + "\n"

lexer = (here / "lexer.lm").read_text()
# 从 type Tok 之后开始，到 main 之前结束
start = lexer.index("function tok(")
stop = lexer.index("function main")
lex = lexer[start:stop].strip() + "\n"

cg = (here / "codegen_part.lm").read_text()

out = head + "\n-- ---------- 词法器（来自 lexer.lm） ----------\n" + lex + "\n" + cg
(here / "compiler.lm").write_text(out)
print(f"compiler.lm: {out.count(chr(10))} 行")
