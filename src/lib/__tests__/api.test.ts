import { expect, test } from "bun:test";
import { errorKind, errorText, type ErrorKind } from "../api";

test("错误字符串保留分类和原始文案并兼容旧对象", () => {
  const kinds: ErrorKind[] = ["not_sent", "rejected", "uncertain", "local", "unauthorized", "rate_limited"];
  for (const kind of kinds) {
    const value = { kind, message: "失败\n\"内容\"" };
    for (const error of [value, JSON.stringify(value)]) {
      expect(errorKind(error)).toBe(kind);
      expect(errorText(error)).toBe(value.message);
    }
  }
});

test("普通错误与无效封装不会被错误识别为认证或发送状态", () => {
  for (const text of ["失败", "{broken", "null", '{"kind":"unauthorized"}', '{"kind":"other","message":"x"}']) {
    expect(errorText(text)).toBe(text);
    expect(errorKind(text)).toBe("uncertain");
  }
  expect(errorText(new Error("网络中断"))).toBe("网络中断");
  expect(errorText({ message: "旧错误" })).toBe("旧错误");
  expect(errorText(undefined)).toBe("未知错误");
});
