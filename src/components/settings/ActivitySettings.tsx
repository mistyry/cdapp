import { Show, onCleanup, onMount } from "solid-js";
import {
  ACTIVITY_COPY,
  activityError,
  activityPrefs,
  activityStatus,
  customBusy,
  gameStatusText,
  loadActivityPrefs,
  loadActivityStatus,
  loadCustomGames,
  musicStatusText,
  updateActivityPrefs,
} from "../../stores/activity";
import ActivityCustomSection from "./ActivityCustomSection";
import { Note, Row, Section, Switch } from "./parts";

export default function ActivitySettings() {
  let refreshTimer: number | undefined;
  let pollTimer: number | undefined;
  let disposed = false;
  let editingCustom = false;
  let missedCustomRefresh = false;

  const refreshCustomGamesIfIdle = () => {
    if (customBusy()) return;
    if (editingCustom) {
      missedCustomRefresh = true;
      return;
    }
    missedCustomRefresh = false;
    void loadCustomGames();
  };

  const scheduleRefresh = () => {
    if (disposed) return;
    if (refreshTimer !== undefined) window.clearTimeout(refreshTimer);
    refreshTimer = window.setTimeout(() => {
      if (!disposed) {
        void loadActivityStatus();
        refreshCustomGamesIfIdle();
      }
    }, 700);
  };

  const onEditingChange = (editing: boolean) => {
    editingCustom = editing;
    if (!editing && missedCustomRefresh && !disposed && !customBusy()) {
      missedCustomRefresh = false;
      void loadCustomGames();
    }
  };

  onMount(() => {
    void loadActivityPrefs();
    void loadActivityStatus();
    missedCustomRefresh = false;
    void loadCustomGames();
    pollTimer = window.setInterval(() => {
      void loadActivityStatus();
      refreshCustomGamesIfIdle();
    }, 5000);
  });

  onCleanup(() => {
    disposed = true;
    if (refreshTimer !== undefined) window.clearTimeout(refreshTimer);
    if (pollTimer !== undefined) window.clearInterval(pollTimer);
  });

  const toggle = (patch: Partial<{ enabled: boolean; detectGame: boolean; detectMusic: boolean }>) => {
    void updateActivityPrefs(patch).then(() => {
      scheduleRefresh();
    });
  };

  const gameText = () => gameStatusText(activityPrefs(), activityStatus());
  const musicText = () => musicStatusText(activityPrefs(), activityStatus());
  const hasGame = () => activityPrefs().enabled && activityPrefs().detectGame && Boolean(activityStatus().detectedGame);
  const hasMusic = () => activityPrefs().enabled && activityPrefs().detectMusic && Boolean(activityStatus().detectedMusic);

  return (
    <>
      <Section
        title={ACTIVITY_COPY.reportSection}
        notes={<Show when={activityError()}>{(m) => <Note warn>{m()}</Note>}</Show>}
      >
        <Row label={ACTIVITY_COPY.enabledLabel} for="st-act-enabled">
          <Switch
            id="st-act-enabled"
            label={ACTIVITY_COPY.enabledLabel}
            checked={activityPrefs().enabled}
            onChange={(enabled) => toggle({ enabled })}
          />
        </Row>
        <div class="st-divider" />
        <Row label={ACTIVITY_COPY.gameLabel} for="st-act-game">
          <Switch
            id="st-act-game"
            label={ACTIVITY_COPY.gameLabel}
            checked={activityPrefs().detectGame}
            disabled={!activityPrefs().enabled}
            onChange={(detectGame) => toggle({ detectGame })}
          />
        </Row>
        <Row label={ACTIVITY_COPY.musicLabel} for="st-act-music">
          <Switch
            id="st-act-music"
            label={ACTIVITY_COPY.musicLabel}
            checked={activityPrefs().detectMusic}
            disabled={!activityPrefs().enabled}
            onChange={(detectMusic) => toggle({ detectMusic })}
          />
        </Row>
      </Section>

      <Section title={ACTIVITY_COPY.statusSection}>
        <Row label={ACTIVITY_COPY.currentGameLabel}>
          <span
            class="st-status-val"
            classList={{ empty: !hasGame() }}
            data-tip={hasGame() ? gameText() : undefined}
          >
            {gameText()}
          </span>
        </Row>
        <Row label={ACTIVITY_COPY.currentMusicLabel}>
          <span
            class="st-status-val"
            classList={{ empty: !hasMusic() }}
            data-tip={hasMusic() ? musicText() : undefined}
          >
            {musicText()}
          </span>
        </Row>
      </Section>

      <ActivityCustomSection onMutated={scheduleRefresh} onEditingChange={onEditingChange} />
    </>
  );
}
