#!/usr/bin/env python3
# 生成压测模块：python3 tools/gen.py --mods 60
# 每个模块：15 个导出函数 + 3 个私有辅助；覆盖结构体字段访问、字符串、循环、递归、数组
import argparse, pathlib

TMPL = '''-- 压测模块 {mod}（tools/gen.py 生成，勿手改）
-- 复用 strutil 的 trim/lower/replace_all，形成真实依赖边
import "strutil.lm"

module {mod}

  export function {p}_span_len(s: Span): int
    local n = s.hi - s.lo;
    if n < 0 then
      return 0;
    end;
    return n;
  end

  export function {p}_span_file_has(s: Span, sub: string): bool
    return index_of(s.file, sub) >= 0;
  end

  export function {p}_entry_score(e: Entry): int
    return #e.key * {k} + #e.val * 2 + #e.tag;
  end

  export function {p}_sum_range(n: int): int
    local total = 0;
    for i = 0, n - 1 do
      total = total + i * {k} - i / 2;
    end;
    return total;
  end

  export function {p}_clamp(v: int, lo: int, hi: int): int
    if v < lo then
      return lo;
    end;
    if v > hi then
      return hi;
    end;
    return v;
  end

  export function {p}_fib(n: int): int
    if n < 2 then
      return n;
    end;
    return {p}_fib(n - 1) + {p}_fib(n - 2);
  end

  export function {p}_count_char(s: string, c: int): int
    local n = 0;
    for i = 0, #s - 1 do
      if char_at(s, i) == c then
        n = n + 1;
      end;
    end;
    return n;
  end

  export function {p}_reverse_words(s: string): string
    local words = split(s, 32);
    local out = "";
    local i = #words - 1;
    while i >= 0 do
      if #words[i] > 0 then
        if #out > 0 then
          out = out .. " ";
        end;
        out = out .. words[i];
      end;
      i = i - 1;
    end;
    return out;
  end

  export function {p}_table_width(t: Table): int
    local w = 0;
    for i = 0, #t.headers - 1 do
      if #t.headers[i] > w then
        w = #t.headers[i];
      end;
    end;
    return w;
  end

  export function {p}_stat_avg(s: Stat): int
    if s.count <= 0 then
      return 0;
    end;
    return s.total / s.count;
  end

  export function {p}_stat_span(s: Stat): int
    local d = s.lines - s.words;
    if d < 0 then
      d = 0 - d;
    end;
    return d + s.chars % 97;
  end

  export function {p}_opt_or(o: Opt, d: int): int
    if o.has then
      return o.v;
    end;
    return d;
  end

  export function {p}_hash(s: string): int
    local h = {seed};
    for i = 0, #s - 1 do
      h = h * 31 + char_at(s, i);
      h = h % 1000003;
    end;
    return h;
  end

  export function {p}_bucket(h: int, n: int): int
    if n <= 0 then
      return 0;
    end;
    return h % n;
  end

  export function {p}_pipeline(xs: int[]): int
    return {p}_helper_b(xs) + {p}_bucket({p}_helper_a(#xs), 7);
  end

  export function {p}_title(s: string): string
    return {p}_helper_c(s);
  end

  export function {p}_norm(line: string): string
    local t = trim(line);
    return replace_all(lower(t), "\\t", " ");
  end

  export function {p}_fields(line: string): int
    local ws = split(trim(line), 32);
    local n = 0;
    for i = 0, #ws - 1 do
      if #ws[i] > 0 then
        n = n + 1;
      end;
    end;
    return n;
  end

  export function {p}_slug(s: string): string
    local t = lower(trim(s));
    t = replace_all(t, " ", "-");
    return t;
  end

  function {p}_helper_a(x: int): int
    return {p}_clamp(x * {k}, 0, 1000);
  end

  function {p}_helper_b(xs: int[]): int
    local s = 0;
    for i = 0, #xs - 1 do
      s = s + {p}_helper_a(xs[i]);
    end;
    return s;
  end

  function {p}_helper_c(s: string): string
    local t = lower(s);
    return upper(substr(t, 0, 1)) .. substr(t, 1, #t);
  end

end
'''

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--mods", type=int, default=60)
    ap.add_argument("--dir", default="src")
    a = ap.parse_args()
    d = pathlib.Path(a.dir)
    names = []
    for i in range(1, a.mods + 1):
        mod = f"gen{i:02d}"
        names.append(mod)
        body = TMPL.format(mod=mod, p=f"g{i:02d}", k=(i % 7) + 2, seed=(i * 977) % 4099)
        (d / f"{mod}.lm").write_text(body)
    idx = "\n".join(f'import "{n}.lm"' for n in names)
    (d / "gen_all.lm").write_text("-- 汇总 import（tools/gen.py 生成）\n" + idx + "\n")
    lines = sum(len((d / f"{n}.lm").read_text().splitlines()) for n in names)
    other = sum(len(f.read_text().splitlines()) for f in d.glob("*.lm") if f.stem not in names)
    print("生成 %d 个模块 %d 行；工程合计 %d 行" % (a.mods, lines, lines + other))

if __name__ == "__main__":
    main()
