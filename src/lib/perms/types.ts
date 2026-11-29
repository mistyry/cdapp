export type PermsPlatform = "kook" | "oopz";

export type RoleKind = "owner" | "everyone" | "custom";

export type Role = {
  id: number;
  name: string;
  color: number;
  position: number;
  hoist: boolean;
  permissions: number;
  kind?: RoleKind;
  rank?: number;
};

export type GuildAccess = {
  guildId: string;
  ownerId: string;
  master: boolean;
  myRoles: number[];
  roles: Role[];
  privateChannels?: string[];
  defaultChannelId?: string;
  everyoneRoleId?: number;
  ownerRoleId?: number;
  privilegeKeys?: string[];
  systemGroupId?: string;
};

export type Overwrite = { roleId: number; allow: number; deny: number };
export type UserOverwrite = { userId: string; allow: number; deny: number };

export type OopzChannelAccess = {
  accessEnabled: boolean;
  textControlEnabled: boolean;
  textRoles: number[];
  voiceControlEnabled: boolean;
  voiceRoles: number[];
  articleControlEnabled: boolean;
  articleRoles: number[];
  textGapSecond: number;
  articleGapSecond: number;
  commentGapSecond: number;
  voiceQuality?: string;
  voiceDelay?: string;
};

export type RestrictedBadge = "none" | "private" | "password" | "readonly";

export type GuildCaps = {
  manageCategories: boolean;
  manageChannels: boolean;
  manageRoles: boolean;
  assignMemberRoles: boolean;
  kickMembers: boolean;
  banMembers: boolean;
  moveVoice: boolean;
  voiceMute: boolean;
  voiceDeafen: boolean;
};

export type ChannelCaps = {
  canView: boolean;
  canSend: boolean;
  canUpload: boolean;
  canReact: boolean;
  canManageMessages: boolean;
  canConnectVoice: boolean;
  canSpeak: boolean;
  canVoiceManage: boolean;
  canServerMute: boolean;
  canServerDeafen: boolean;
  canPostArticle: boolean;
  canReplyArticle: boolean;
  canEdit: boolean;
  canDelete: boolean;
  canManagePermissions: boolean;
  canSort: boolean;
  restrictedBadge: RestrictedBadge;
};

export type ChannelPermNode = {
  id: string;
  type: "text" | "voice" | "unknown";
  article?: boolean;
  secret?: boolean;
  password?: boolean;
  isPrivate?: boolean;
  overwrites?: Overwrite[];
  userOverwrites?: UserOverwrite[];
  oopzAccess?: OopzChannelAccess;
};

export type CategoryPermNode = {
  id: string;
  loose?: boolean;
  overwrites?: Overwrite[];
  userOverwrites?: UserOverwrite[];
  isPrivate?: boolean;
};
