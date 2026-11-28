import { expect, test } from "bun:test";
import { closeParens, inline, isJumboKmd, parse, parsePhrase, safeUrl, toPlain, MAX_PARSE, type Names } from "../kmarkdown";

const names: Names = { user: (id) => ({ u1: "小明", u2: "小明" } as Record<string, string>)[id], role: (id) => (id === "7" ? "管理" : undefined), channel: (id) => (id === "c1" ? "闲聊" : undefined) };

test("链接右括号匹配跳过嵌套、转义与换行", () => {
  const s = "a(b(c)d)e \\) f)\ng)";
  const c = closeParens(s);
  expect(c[2]).toBe(7);
  expect(c[4]).toBe(5);
  expect(c[8]).toBe(14);
  expect(c[16]).toBe(17);
  expect(closeParens("(x\n)")[1]).toBe(-1);
  expect(inline("[a](https://x/(1))")).toEqual([{ t: "link", href: "https://x/(1)", c: [{ t: "text", v: "a" }] }]);
  expect(inline("[a](b\n)")).toEqual([{ t: "text", v: "[a](b" }, { t: "br" }, { t: "text", v: ")" }]);
});

test("大量未闭合链接解析耗时线性", () => {
  const time = (n: number) => {
    const s = "[a](".repeat(n);
    const t = performance.now();
    for (let k = 0; k < 3; k++) inline(s);
    return performance.now() - t;
  };
  time(1000);
  const small = time(4000);
  const big = time(16000);
  expect(big / Math.max(small, 0.5)).toBeLessThan(8);
});

test("多行中文保留换行", () => {
  expect(parse("第一行\n第二行")).toEqual([{ t: "p", c: [{ t: "text", v: "第一行" }, { t: "br" }, { t: "text", v: "第二行" }] }]);
});

test("同名用户按 ID 区分", () => {
  const n = inline("(met)u1(met)(met)u2(met)(met)nobody(met)");
  expect(n).toEqual([{ t: "met", id: "u1" }, { t: "met", id: "u2" }, { t: "met", id: "nobody" }]);
  expect(toPlain(parse("(met)nobody(met)"), names)).toBe("@未知用户");
  expect(inline("@小明 a@b.com")).toEqual([{ t: "text", v: "@小明 a@b.com" }]);
});

test("强调、删除线、下划线、剧透、角色与频道", () => {
  expect(inline("**粗***斜*~~删~~(ins)下(ins)(spl)秘(spl)(rol)7(rol)(chn)c1(chn)")).toEqual([
    { t: "b", c: [{ t: "text", v: "粗" }] }, { t: "i", c: [{ t: "text", v: "斜" }] }, { t: "s", c: [{ t: "text", v: "删" }] },
    { t: "u", c: [{ t: "text", v: "下" }] }, { t: "spl", c: [{ t: "text", v: "秘" }] }, { t: "rol", id: "7" }, { t: "chn", id: "c1" },
  ]);
  expect(inline("2 * 3 * 4")).toEqual([{ t: "text", v: "2 * 3 * 4" }]);
});

test("代码块内不解析标记", () => {
  const b = parse("前\n```js\n**x** <b>(met)u1(met)\n```\n后");
  expect(b[1]).toEqual({ t: "pre", lang: "js", v: "**x** <b>(met)u1(met)" });
  expect(inline("`**a**`")).toEqual([{ t: "code", v: "**a**" }]);
  expect(parse("```\n未闭合")[0].t).toBe("p");
});

test("特殊字符与 HTML 按文字保留", () => {
  expect(inline("<script>alert(1)</script> &amp;")).toEqual([{ t: "text", v: "<script>alert(1)</script> &amp;" }]);
  expect(inline("\\*不是斜体\\* \\(met\\)")).toEqual([{ t: "text", v: "*不是斜体* (met)" }]);
});

test("异常链接不可点击", () => {
  expect(safeUrl("javascript:alert(1)")).toBeNull();
  expect(safeUrl("JaVaScRiPt:x")).toBeNull();
  expect(safeUrl("data:text/html,x")).toBeNull();
  expect(safeUrl("https://")).toBeNull();
  expect(inline("[点我](javascript:alert(1))").some((n) => n.t === "link")).toBe(false);
  expect(inline("[官网](https://kookapp.cn)")).toEqual([{ t: "link", href: "https://kookapp.cn/", c: [{ t: "text", v: "官网" }] }]);
  expect(inline("看 https://a.com/x?y=1。")).toEqual([{ t: "text", v: "看 " }, { t: "link", href: "https://a.com/x?y=1", c: [{ t: "text", v: "https://a.com/x?y=1" }] }, { t: "text", v: "。" }]);
});

test("表情与引用块", () => {
  expect(inline("(emj)赞(emj)[123/abc]")).toEqual([{ t: "emj", name: "赞", id: "123/abc" }]);
  expect(inline("(emj)赞(emj)[bad/id!]")).toEqual([{ t: "text", v: "赞" }]);
  expect(parse("> 引用\n> 二行\n\n正文")[0]).toEqual({ t: "quote", c: [{ t: "p", c: [{ t: "text", v: "引用" }, { t: "br" }, { t: "text", v: "二行" }] }] });
});

test("未闭合标记与超长文本稳定", () => {
  expect(inline("**a (met)x [b](")).toEqual([{ t: "text", v: "**a (met)x [b](" }]);
  const big = "*(met)[**~~(spl)`".repeat(5000);
  const t0 = performance.now();
  const b = parse(big);
  expect(performance.now() - t0).toBeLessThan(2000);
  expect(b.length).toBeGreaterThan(0);
  const long = "啊".repeat(MAX_PARSE + 10);
  expect(toPlain(parse(long), names).length).toBe(MAX_PARSE + 10);
});

test("引用跨单个换行延续，空行结束", () => {
  expect(parse("> 第一行\n第二行\n\n正文")[0]).toEqual({ t: "quote", c: [{ t: "p", c: [{ t: "text", v: "第一行" }, { t: "br" }, { t: "text", v: "第二行" }] }] });
  expect(parse("> a\nb\n\nc")[0]).toEqual({ t: "quote", c: [{ t: "p", c: [{ t: "text", v: "a" }, { t: "br" }, { t: "text", v: "b" }] }] });
  expect(toPlain(parse("> a\nb\n\nc").slice(1), names)).toBe("c");
});

test("链接地址支持转义与配对括号", () => {
  expect(inline("[x](https://a.com/p\\(1\\))")).toEqual([{ t: "link", href: "https://a.com/p(1)", c: [{ t: "text", v: "x" }] }]);
  expect(inline("[x](https://a.com/wiki/Foo_(bar))")).toEqual([{ t: "link", href: "https://a.com/wiki/Foo_(bar)", c: [{ t: "text", v: "x" }] }]);
});

test("大量无效裸链接在限时内处理", () => {
  const s = "http://%".repeat(2500);
  const t = performance.now();
  const b = parse(s);
  expect(performance.now() - t).toBeLessThan(50);
  expect(toPlain(b, names)).toBe(s);
  const long = "https://a.com/" + "a".repeat(5000);
  expect(inline(long)[0]).toMatchObject({ t: "link" });
});

test("文件卡片解析为 file 部分，非 http 地址不可点击", async () => {
  const { parseCards } = await import("../content");
  const c = parseCards(JSON.stringify([{ type: "card", theme: "none", size: "lg", modules: [{ type: "file", title: "a.zip", src: "https://x/a.zip", size: 10, canDownload: true }] }]))!;
  expect(c[0].other).toBe(false);
  expect(c[0].parts[0]).toEqual({ t: "file", name: "a.zip", url: "https://x/a.zip", size: 10 });
  const bad = parseCards(JSON.stringify([{ modules: [{ type: "file", title: "b", src: "javascript:x" }] }]))!;
  expect(bad[0].parts[0]).toMatchObject({ t: "file", url: null });
});

test("支持 font 主题、块级分隔线、粗斜体、尾随空格加粗与 OOPZ 图文贴纸标记", () => {
  expect(inline("🗺 (font)大逃杀(font)[success]")).toEqual([
    { t: "text", v: "🗺 " },
    { t: "font", theme: "success", c: [{ t: "text", v: "大逃杀" }] },
  ]);
  expect(inline("(font)**重要**(font)[danger]")).toEqual([
    { t: "font", theme: "danger", c: [{ t: "b", c: [{ t: "text", v: "重要" }] }] },
  ]);
  expect(inline("(font)未知(font)[unknown]")).toEqual([{ t: "text", v: "未知" }]);
  expect(inline("(font)坏(font)[red;color:blue]")).toEqual([{ t: "text", v: "(font)坏(font)[red;color:blue]" }]);
  expect(toPlain(parse("🗺 (font)大逃杀(font)[success]"), names)).toBe("🗺 大逃杀");

  expect(parse("上\n---\n下")).toEqual([
    { t: "p", c: [{ t: "text", v: "上" }] },
    { t: "hr" },
    { t: "p", c: [{ t: "text", v: "下" }] },
  ]);
  expect(toPlain(parse("上\n---\n下"), names)).toBe("上 下");

  expect(inline("***2024/2/29***")).toEqual([
    { t: "b", c: [{ t: "i", c: [{ t: "text", v: "2024/2/29" }] }] },
  ]);
  expect(inline("***(ins)~~?~~(ins)***")).toEqual([
    { t: "b", c: [{ t: "i", c: [{ t: "u", c: [{ t: "s", c: [{ t: "text", v: "?" }] }] }] }] },
  ]);

  expect(inline("**Message **\n正文")).toEqual([
    { t: "b", c: [{ t: "text", v: "Message " }] },
    { t: "br" },
    { t: "text", v: "正文" },
  ]);
  expect(inline("**   **")).toEqual([{ t: "text", v: "**   **" }]);

  expect(inline("![IMAGE](https://a.com/x.png)")).toEqual([
    { t: "text", v: "!" },
    { t: "link", href: "https://a.com/x.png", c: [{ t: "text", v: "IMAGE" }] },
  ]);
  expect(inline("出拳 ![STICKER]('024')").some((n) => n.t === "sticker")).toBe(false);
  expect(inline("(font)(font)[danger]")).toEqual([{ t: "text", v: "(font)(font)[danger]" }]);
  expect(toPlain(parse("---"), names)).toBe("---");

  expect(inline("![IMAGEw708h934](/im/a.webp)\n往外走！", 0, { oopz: true })).toEqual([
    { t: "img", key: "/im/a.webp", w: 708, h: 934 },
    { t: "br" },
    { t: "text", v: "往外走！" },
  ]);
  expect(inline("出拳 ![STICKER]('024')", 0, { oopz: true })).toEqual([
    { t: "text", v: "出拳 " },
    { t: "sticker", id: "024" },
  ]);
  expect(inline(`哈\u{10320f}\u{103209}\u{e001}`, 0, { oopz: true })).toEqual([
    { t: "text", v: "哈" },
    { t: "oopz-emj", hex: "10320f", name: "狗头" },
    { t: "oopz-emj", hex: "103209", name: "表情" },
    { t: "text", v: "[表情]" },
  ]);
  expect(toPlain(parse("![IMAGEw708h934](/im/a.webp)\n往外走！ ![STICKER]('024') \u{103200}", { oopz: true }), names)).toBe("[图片] 往外走！ [贴纸] [无语]");
});

test("短语内联模式去除块级、链接与剧透交互，并支持禁用单表情放大", () => {
  expect(isJumboKmd("👍")).toBe(true);
  expect(isJumboKmd("👍", { jumbo: true })).toBe(true);
  expect(isJumboKmd("👍", { jumbo: false })).toBe(false);
  expect(isJumboKmd("(emj)笑(emj)[100/a]", { jumbo: false })).toBe(false);
  expect(isJumboKmd("👍", { hasMedia: true })).toBe(false);

  const phrase = parsePhrase(
    "---\n**粗***斜*~~删~~(ins)下(ins)`码`(font)红(font)[danger](emj)赞(emj)[100/a](met)u1(met)[**链**](https://kookapp.cn)(spl)秘(met)u1(met)(spl)",
    undefined,
    names,
  );
  expect(phrase).toEqual([
    { t: "text", v: "---" },
    { t: "text", v: " " },
    { t: "b", c: [{ t: "text", v: "粗" }] },
    { t: "i", c: [{ t: "text", v: "斜" }] },
    { t: "s", c: [{ t: "text", v: "删" }] },
    { t: "u", c: [{ t: "text", v: "下" }] },
    { t: "code", v: "码" },
    { t: "font", theme: "danger", c: [{ t: "text", v: "红" }] },
    { t: "emj", name: "赞", id: "100/a" },
    { t: "met", id: "u1" },
    { t: "b", c: [{ t: "text", v: "链" }] },
    { t: "text", v: "秘@小明" },
  ]);
  const mediaPhrase = parsePhrase("![IMAGEw10h10](/im/a.webp) ![STICKER]('024')", { oopz: true }, names);
  expect(mediaPhrase).toEqual([
    { t: "text", v: "[图片]" },
    { t: "text", v: " " },
    { t: "text", v: "[贴纸]" },
  ]);
  const multiLine = parsePhrase("第一行\n(emj)赞(emj)[100/a]\n第二行", { preserveLines: true }, names);
  expect(multiLine).toEqual([
    { t: "text", v: "第一行" },
    { t: "text", v: "\n" },
    { t: "emj", name: "赞", id: "100/a" },
    { t: "text", v: "\n" },
    { t: "text", v: "第二行" },
  ]);
  expect(parsePhrase("(spl)一行\n二行(spl)", { preserveLines: true }, names)).toEqual([
    { t: "text", v: "一行\n二行" },
  ]);
  expect(parsePhrase("(spl)一行\n二行(spl)", undefined, names)).toEqual([
    { t: "text", v: "一行 二行" },
  ]);
});

test("剧透标签支持内部首尾空格并拒绝纯空白", () => {
  expect(inline("(spl) soₒo... (spl)")).toEqual([
    { t: "spl", c: [{ t: "text", v: " soₒo... " }] },
  ]);
  expect(inline("୨⋆(spl)𝓙𝓲𝓪(spl)⋆୧")).toEqual([
    { t: "text", v: "୨⋆" },
    { t: "spl", c: [{ t: "text", v: "𝓙𝓲𝓪" }] },
    { t: "text", v: "⋆୧" },
  ]);
  expect(inline("(spl) (emj)赞(emj)[100/a] (spl)")).toEqual([
    { t: "spl", c: [{ t: "text", v: " " }, { t: "emj", name: "赞", id: "100/a" }, { t: "text", v: " " }] },
  ]);
  expect(inline("(spl)   (spl)")).toEqual([{ t: "text", v: "(spl)   (spl)" }]);
  expect(inline("(spl)(spl)")).toEqual([{ t: "text", v: "(spl)(spl)" }]);
});
