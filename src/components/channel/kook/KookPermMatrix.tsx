import { For } from "solid-js";
import Check from "lucide-solid/icons/check";
import Slash from "lucide-solid/icons/slash";
import X from "lucide-solid/icons/x";
import type { KookChannelPermGroup } from "../../../lib/perms";
import {
  getPermTriState,
  isKookPermItemDisabled,
  type PermTriState,
} from "./kookChannelMeta";

export default function KookPermMatrix(p: {
  groups: KookChannelPermGroup[];
  allow: number;
  deny: number;
  callerPerms: number;
  busy: boolean;
  onChange: (bit: number, next: PermTriState) => void;
}) {
  return (
    <div class="cm-perm-matrix">
      <For each={p.groups}>
        {(grp) => (
          <section class="cm-perm-group">
            <h4 class="cm-perm-group-title">{grp.title}</h4>
            <For each={grp.items}>
              {(item) => {
                const state = () => getPermTriState(p.allow, p.deny, item.bit);
                const disabled = () =>
                  p.busy || isKookPermItemDisabled(item, p.allow, p.deny, p.callerPerms);
                return (
                  <div class="cm-perm-row" data-perm-row-bit={item.bit}>
                    <span class="cm-perm-name">{item.name}</span>
                    <div class="cm-tri-group" role="group" aria-label={item.name}>
                      <button
                        type="button"
                        class={`cm-tri-btn deny ${state() === "deny" ? "on" : ""}`}
                        aria-pressed={state() === "deny"}
                        aria-label={`拒绝 ${item.name}`}
                        title="拒绝"
                        data-perm-bit={item.bit}
                        data-perm-state="deny"
                        disabled={disabled()}
                        onClick={() => p.onChange(item.bit, "deny")}
                      >
                        <X size={14} stroke-width={2.4} />
                      </button>
                      <button
                        type="button"
                        class={`cm-tri-btn inherit ${state() === "inherit" ? "on" : ""}`}
                        aria-pressed={state() === "inherit"}
                        aria-label={`继承 ${item.name}`}
                        title="继承"
                        data-perm-bit={item.bit}
                        data-perm-state="inherit"
                        disabled={disabled()}
                        onClick={() => p.onChange(item.bit, "inherit")}
                      >
                        <Slash size={13} stroke-width={2.2} />
                      </button>
                      <button
                        type="button"
                        class={`cm-tri-btn allow ${state() === "allow" ? "on" : ""}`}
                        aria-pressed={state() === "allow"}
                        aria-label={`允许 ${item.name}`}
                        title="允许"
                        data-perm-bit={item.bit}
                        data-perm-state="allow"
                        disabled={disabled()}
                        onClick={() => p.onChange(item.bit, "allow")}
                      >
                        <Check size={14} stroke-width={2.4} />
                      </button>
                    </div>
                  </div>
                );
              }}
            </For>
          </section>
        )}
      </For>
    </div>
  );
}
