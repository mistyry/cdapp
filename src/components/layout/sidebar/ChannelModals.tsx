import { Match, Switch } from "solid-js";
import { api, type Platform } from "../../../lib/api";
import type { KookChannelPermKind } from "../../../lib/perms";
import type { Channel } from "../../../stores/types";
import { reloadChannels } from "../../../stores/session";
import ConfirmModal from "../../common/ConfirmModal";
import type { KookMenuAction } from "../../channel/kook/KookChannelMenu";
import KookChannelModal, { type KookModalMode } from "../../channel/kook/KookChannelModal";
import KookChannelPermModal from "../../channel/kook/KookChannelPermModal";
import type { OopzMenuAction } from "../../channel/oopz/OopzChannelMenu";
import OopzChannelCreateModal, {
  type OopzChannelCreateSpec,
} from "../../channel/oopz/OopzChannelCreateModal";
import OopzChannelSettingModal from "../../channel/oopz/OopzChannelSettingModal";
import OopzGroupModal, { type OopzGroupModalSpec } from "../../channel/oopz/OopzGroupModal";

export type SidebarModalState =
  | { kind: "kook_channel"; spec: KookModalMode }
  | {
      kind: "kook_perm";
      guildId: string;
      channelId: string;
      channelName: string;
      permKind: KookChannelPermKind;
      hasParent: boolean;
    }
  | { kind: "kook_sync"; guildId: string; channelId: string; channelName: string }
  | { kind: "oopz_group"; spec: OopzGroupModalSpec }
  | { kind: "oopz_channel_create"; spec: OopzChannelCreateSpec }
  | {
      kind: "oopz_channel_setting";
      area: string;
      channelId: string;
      initialName: string;
      isHome: boolean;
    }
  | { kind: "delete_category"; platform: Platform; guildId: string; groupId: string; name: string }
  | { kind: "delete_channel"; platform: Platform; guildId: string; channelId: string; name: string };

function kookPermKindOf(ch: Channel): KookChannelPermKind {
  if (ch.type === "voice") return "voice";
  if (ch.article) return "article";
  return "text";
}

export function modalForKookAction(action: KookMenuAction): SidebarModalState {
  switch (action.kind) {
    case "create_channel":
      return {
        kind: "kook_channel",
        spec: { mode: "create", guildId: action.guildId, defaultKind: "text", defaultParentId: action.parentId },
      };
    case "create_category":
      return {
        kind: "kook_channel",
        spec: { mode: "create", guildId: action.guildId, defaultKind: "category" },
      };
    case "edit_category":
      return {
        kind: "kook_channel",
        spec: {
          mode: "edit",
          guildId: action.guildId,
          channelId: action.group.id,
          isCategory: true,
          initialName: action.group.name,
          initialKind: "category",
        },
      };
    case "perm_category":
      return {
        kind: "kook_perm",
        guildId: action.guildId,
        channelId: action.group.id,
        channelName: action.group.name,
        permKind: "category",
        hasParent: false,
      };
    case "delete_category":
      return {
        kind: "delete_category",
        platform: "kook",
        guildId: action.guildId,
        groupId: action.group.id,
        name: action.group.name,
      };
    case "edit_channel":
      return {
        kind: "kook_channel",
        spec: {
          mode: "edit",
          guildId: action.guildId,
          channelId: action.channel.id,
          isCategory: false,
          initialName: action.channel.name,
          initialKind: kookPermKindOf(action.channel),
        },
      };
    case "perm_channel":
      return {
        kind: "kook_perm",
        guildId: action.guildId,
        channelId: action.channel.id,
        channelName: action.channel.name,
        permKind: kookPermKindOf(action.channel),
        hasParent: Boolean(action.channel.parentId && action.channel.parentId !== "0"),
      };
    case "delete_channel":
      return {
        kind: "delete_channel",
        platform: "kook",
        guildId: action.guildId,
        channelId: action.channel.id,
        name: action.channel.name,
      };
  }
}

export function modalForOopzAction(action: OopzMenuAction): SidebarModalState {
  switch (action.kind) {
    case "create_channel":
      return {
        kind: "oopz_channel_create",
        spec: { mode: "create", area: action.guildId, defaultGroupId: action.groupId },
      };
    case "create_category":
      return { kind: "oopz_group", spec: { mode: "create", area: action.guildId } };
    case "rename_category":
      return {
        kind: "oopz_group",
        spec: {
          mode: "rename",
          area: action.guildId,
          groupId: action.group.id,
          initialName: action.group.name,
        },
      };
    case "delete_category":
      return {
        kind: "delete_category",
        platform: "oopz",
        guildId: action.guildId,
        groupId: action.group.id,
        name: action.group.name,
      };
    case "edit_channel":
      return {
        kind: "oopz_channel_setting",
        area: action.guildId,
        channelId: action.channel.id,
        initialName: action.channel.name,
        isHome: Boolean(action.channel.home),
      };
    case "copy_channel":
      return {
        kind: "oopz_channel_create",
        spec: {
          mode: "copy",
          area: action.guildId,
          channelId: action.channel.id,
          sourceName: action.channel.name,
        },
      };
    case "delete_channel":
      return {
        kind: "delete_channel",
        platform: "oopz",
        guildId: action.guildId,
        channelId: action.channel.id,
        name: action.channel.name,
      };
  }
}

export default function ChannelModals(p: {
  modal: SidebarModalState | null;
  onClose: () => void;
}) {
  return (
    <Switch>
      <Match when={p.modal?.kind === "kook_channel" ? p.modal : undefined}>
        {(m) => <KookChannelModal spec={m().spec} onClose={p.onClose} />}
      </Match>
      <Match when={p.modal?.kind === "kook_perm" ? p.modal : undefined}>
        {(m) => (
          <KookChannelPermModal
            guildId={m().guildId}
            channelId={m().channelId}
            channelName={m().channelName}
            kind={m().permKind}
            hasParent={m().hasParent}
            onClose={p.onClose}
          />
        )}
      </Match>
      <Match when={p.modal?.kind === "kook_sync" ? p.modal : undefined}>
        {(m) => (
          <ConfirmModal
            title="同步分组权限"
            body="将频道权限同步为目标分组设置"
            confirmLabel="同步"
            kind="kook-sync-perms"
            onConfirm={async () => {
              await api.kookChannelRoleSync(m().channelId, m().guildId);
              await reloadChannels(m().guildId);
            }}
            onClose={p.onClose}
          />
        )}
      </Match>
      <Match when={p.modal?.kind === "oopz_group" ? p.modal : undefined}>
        {(m) => <OopzGroupModal spec={m().spec} onClose={p.onClose} />}
      </Match>
      <Match when={p.modal?.kind === "oopz_channel_create" ? p.modal : undefined}>
        {(m) => <OopzChannelCreateModal spec={m().spec} onClose={p.onClose} />}
      </Match>
      <Match when={p.modal?.kind === "oopz_channel_setting" ? p.modal : undefined}>
        {(m) => (
          <OopzChannelSettingModal
            area={m().area}
            channelId={m().channelId}
            initialName={m().initialName}
            isHome={m().isHome}
            onClose={p.onClose}
          />
        )}
      </Match>
      <Match when={p.modal?.kind === "delete_category" ? p.modal : undefined}>
        {(m) => (
          <ConfirmModal
            title={m().platform === "oopz" ? "删除分类" : "删除分组"}
            body={m().platform === "oopz" ? "子频道将保留并移至无分类" : "子频道将保留并移至无分组"}
            confirmLabel="删除"
            danger
            kind="delete-category"
            onConfirm={async () => {
              if (m().platform === "oopz") await api.oopzGroupDelete(m().guildId, m().groupId);
              else await api.kookChannelDelete(m().groupId, m().guildId);
              await reloadChannels(m().guildId);
            }}
            onClose={p.onClose}
          />
        )}
      </Match>
      <Match when={p.modal?.kind === "delete_channel" ? p.modal : undefined}>
        {(m) => (
          <ConfirmModal
            title="删除频道"
            body={`确认删除 ${m().name}`}
            confirmLabel="删除"
            danger
            kind="delete-channel"
            onConfirm={async () => {
              if (m().platform === "oopz") await api.oopzChannelDelete(m().guildId, m().channelId);
              else await api.kookChannelDelete(m().channelId, m().guildId);
              await reloadChannels(m().guildId);
            }}
            onClose={p.onClose}
          />
        )}
      </Match>
    </Switch>
  );
}
