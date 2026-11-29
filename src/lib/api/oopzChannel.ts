import { invokeOopz, withOptional } from "./invoke";

export type OopzChannelType = "TEXT" | "VOICE" | "ARTICLE";

export type OopzChannelCreateReq = {
  area: string;
  name: string;
  type: OopzChannelType;
  groupId?: string | null;
  maxMember?: number;
};

export type OopzChannelDragGroup = {
  groupId: string;
  channels: string[];
};

export type OopzMemberItem = {
  uid: string;
  name: string;
  nickname: string;
  pid: string;
  avatar: string;
};

export type OopzChannelSetting = {
  channel: string;
  areaId: string;
  groupId: string;
  name: string;
  type: string;
  memberPublic: boolean;
  voiceControlEnabled: boolean;
  textControlEnabled: boolean;
  articleControlEnabled: boolean;
  voiceRoles: number[];
  textRoles: number[];
  articleRoles: number[];
  textGapSecond: number;
  articleGapSecond: number;
  commentGapSecond: number;
  voiceQuality: string;
  voiceDelay: string;
  maxMember: number;
  secret: boolean;
  accessControlEnabled: boolean;
  accessibleRoles: number[];
  accessibleMembers: string[];
  accessibleMemberItems: OopzMemberItem[];
  hasPassword: boolean;
  password: string;
};

export type OopzChannelSettingEdit = {
  area: string;
  channel: string;
  name?: string;
  textGapSecond?: number;
  articleGapSecond?: number;
  commentGapSecond?: number;
  voiceQuality?: string;
  voiceDelay?: string;
  maxMember?: number;
  memberPublic?: boolean;
  voiceControlEnabled?: boolean;
  textControlEnabled?: boolean;
  articleControlEnabled?: boolean;
  textRoles?: number[];
  voiceRoles?: number[];
  articleRoles?: number[];
  accessControlEnabled?: boolean;
  accessibleRoles?: number[];
  accessibleMembers?: string[];
  hasPassword?: boolean;
  password?: string;
};

export const oopzGroupCreate = (area: string, name: string) =>
  invokeOopz<string>("oopz_group_create", { area, name });

export const oopzGroupRename = (area: string, groupId: string, name: string) =>
  invokeOopz<void>("oopz_group_rename", { area, groupId, name });

export const oopzGroupDelete = (area: string, groupId: string) =>
  invokeOopz<void>("oopz_group_delete", { area, groupId });

export const oopzGroupDrag = (area: string, groups: string[]) =>
  invokeOopz<void>("oopz_group_drag", { area, groups });

export const oopzChannelCreate = (req: OopzChannelCreateReq) =>
  invokeOopz<string>("oopz_channel_create", { req });

export const oopzChannelCopy = (area: string, channel: string, name: string) =>
  invokeOopz<string>("oopz_channel_copy", { area, channel, name });

export const oopzChannelDelete = (area: string, channel: string) =>
  invokeOopz<void>("oopz_channel_delete", { area, channel });

export const oopzChannelDrag = (
  area: string,
  channel: string,
  channels: string[],
  groupId?: string | null,
) =>
  invokeOopz<void>(
    "oopz_channel_drag",
    withOptional({ area, channel, channels }, { groupId: groupId ?? undefined }),
  );

export const oopzChannelDragsBatch = (area: string, groups: OopzChannelDragGroup[]) =>
  invokeOopz<void>("oopz_channel_drags_batch", { area, groups });

export const oopzChannelSettingGet = (channel: string, area?: string) =>
  invokeOopz<OopzChannelSetting>(
    "oopz_channel_setting_get",
    withOptional({ channel }, { area }),
  );

export const oopzChannelSettingEdit = (req: OopzChannelSettingEdit) =>
  invokeOopz<OopzChannelSetting>("oopz_channel_setting_edit", { req });

export const oopzPrivateMemberSearch = (area: string, keyword: string, page?: number) =>
  invokeOopz<OopzMemberItem[]>(
    "oopz_private_member_search",
    withOptional({ area, keyword }, { page }),
  );

export const oopzChannelApi = {
  oopzGroupCreate,
  oopzGroupRename,
  oopzGroupDelete,
  oopzGroupDrag,
  oopzChannelCreate,
  oopzChannelCopy,
  oopzChannelDelete,
  oopzChannelDrag,
  oopzChannelDragsBatch,
  oopzChannelSettingGet,
  oopzChannelSettingEdit,
  oopzPrivateMemberSearch,
};
