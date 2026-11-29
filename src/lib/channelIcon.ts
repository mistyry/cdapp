import {
  isKookChannelRestricted,
  isOopzAccessEnabled,
  type ChannelCaps,
  type RestrictedBadge,
} from "./perms";
import type { Channel } from "../stores/types";

export type ChannelIcon = {
  base: "text" | "voice" | "article" | "unknown";
  home: boolean;
  lock: boolean;
  restricted: boolean;
  badge: RestrictedBadge;
  label: string;
  parts: string[];
};

export function channelIcon(c: Channel, caps: ChannelCaps | null): ChannelIcon {
  const base = c.article ? "article" : c.type;
  const home = base === "text" && Boolean(c.home);
  const lock = base === "voice" && Boolean(c.password);
  const privateFlag = c.oopzAccess !== undefined
    ? isOopzAccessEnabled(c)
    : Boolean(c.secret && !c.password) || isKookChannelRestricted(c);
  const restricted = caps?.restrictedBadge === "private" || privateFlag;
  const badge: RestrictedBadge = caps?.restrictedBadge ?? (lock ? "password" : restricted ? "private" : "none");
  const kind =
    home ? "主页频道"
    : base === "text" ? "文字频道"
    : base === "voice" ? (c.temp ? "临时语音频道" : "语音频道")
    : base === "article" ? "帖子频道"
    : "暂不支持此类频道";
  const parts = [
    caps !== null && base === "voice" && !caps.canConnectVoice ? "没有连接权限" : "",
    caps !== null && (base === "text" || base === "article") && !caps.canView ? "无权访问" : "",
    caps !== null && base === "text" && caps.canView && !caps.canSend ? "只读" : "",
    caps !== null && base === "article" && caps.canView && !caps.canPostArticle ? "只读" : "",
    lock ? "需要密码" : "",
    restricted ? "受限频道" : "",
    kind,
  ].filter(Boolean);
  return { base, home, lock, restricted, badge, label: parts[0], parts };
}
