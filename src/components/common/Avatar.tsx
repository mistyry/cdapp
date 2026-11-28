import { Show } from "solid-js";
import Smartphone from "lucide-solid/icons/smartphone";
import type { User } from "../../stores/types";

export default function Avatar(p: { user: User; size?: number; status?: boolean }) {
  const size = () => p.size ?? 40;
  return (
    <div class="avatar" style={{ width: `${size()}px`, height: `${size()}px`, "font-size": `${Math.round(size() * 0.4)}px` }}>
      <Show when={p.user.avatar} fallback={p.user.name.slice(0, 1)}>
        {(src) => <img src={src()} alt="" draggable={false} referrerPolicy="no-referrer" />}
      </Show>
      <Show when={p.status && p.user.online}>
        <Show when={p.user.mobileOnline} fallback={<span class="status" />}>
          <span class="status mobile" role="img" aria-label="手机在线" data-tip="手机在线">
            <Smartphone size={12} stroke-width={2.2} />
          </span>
        </Show>
      </Show>
    </div>
  );
}
