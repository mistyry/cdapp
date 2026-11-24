import { has, Perm } from "./perms";
import type { Channel } from "../stores/types";

export type ChannelIcon = { base: "text" | "voice" | "article" | "unknown"; home: boolean; lock: boolean; restricted: boolean; label: string; parts: string[] };

export function channelIcon(c: Channel, p: number | null): ChannelIcon {
  const base = c.article ? "article" : c.type;
  const home = base === "text" && Boolean(c.home);
  const lock = base === "voice" && Boolean(c.password);
  const limit = base === "voice" ? Perm.VIEW | Perm.VOICE_CONNECT : Perm.VIEW;
  const restricted = Boolean(c.secret) || (c.overwrites ?? []).some((o) => o.roleId === 0 && (o.deny & limit) !== 0);
  const kind = home ? "主页频道" : base === "text" ? "文字频道" : base === "voice" ? (c.temp ? "临时语音频道" : "语音频道") : base === "article" ? "帖子频道" : "暂不支持此类频道";
  const parts = [
    p !== null && base === "voice" && !has(p, Perm.VOICE_CONNECT) ? "没有连接权限" : "",
    p !== null && (base === "text" || base === "article") && !has(p, Perm.VIEW) ? "无权访问" : "",
    p !== null && base === "text" && has(p, Perm.VIEW) && !has(p, Perm.SEND) ? "只读" : "",
    lock ? "需要密码" : "",
    restricted ? "受限频道" : "",
    kind,
  ].filter(Boolean);
  return { base, home, lock, restricted, label: parts[0], parts };
}
