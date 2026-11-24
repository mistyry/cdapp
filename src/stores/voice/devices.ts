import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, errorText } from "../../lib/api";
import { startMicTest } from "./micTest";
import { inputs, micTest, outputs, setInputs, setOutputs, vt, type DeviceList, type DeviceOption } from "./state";

let devicesListening: Promise<UnlistenFn> | null = null;

export function watchDevices() {
  devicesListening ??= listen<{ input: boolean; output: boolean }>("audio://devices", ({ payload }) => {
    if (payload.input && inputs.loaded) void loadInputs();
    if (payload.output && outputs.loaded) void loadOutputs();
  }).catch((e) => {
    devicesListening = null;
    throw e;
  });
  return devicesListening;
}

export async function loadInputs() {
  const my = ++vt.inLoad;
  const sel = vt.inSeq;
  setInputs({ loading: true, error: null });
  try {
    const r = await api.audioInputs();
    if (my !== vt.inLoad) return;
    if (sel === vt.inSeq) vt.inOk = r.selected;
    setInputs({ devices: r.devices, loading: false, loaded: true, ...(sel === vt.inSeq ? { selected: r.selected } : {}) });
  } catch (e) {
    if (my === vt.inLoad) setInputs({ loading: false, error: errorText(e) });
  }
}

export async function loadOutputs() {
  const my = ++vt.outLoad;
  const sel = vt.outSeq;
  setOutputs({ loading: true, error: null });
  try {
    const r = await api.audioOutputs();
    if (my !== vt.outLoad) return;
    if (sel === vt.outSeq) vt.outOk = r.selected;
    setOutputs({ devices: r.devices, loading: false, loaded: true, ...(sel === vt.outSeq ? { selected: r.selected } : {}) });
  } catch (e) {
    if (my === vt.outLoad) setOutputs({ loading: false, error: errorText(e) });
  }
}

export async function selectInput(id: string | null) {
  const my = ++vt.inSeq;
  if (vt.inOk === undefined) vt.inOk = inputs.selected;
  setInputs({ selected: id, error: null });
  try {
    await api.setAudioInput(id);
    if (my > vt.inOkSeq) { vt.inOk = id; vt.inOkSeq = my; }
    if (my === vt.inSeq && micTest.on) void startMicTest();
  } catch (e) {
    if (my === vt.inSeq) setInputs({ selected: vt.inOk ?? null, error: `麦克风切换失败：${errorText(e)}` });
  }
}

export async function selectOutput(id: string | null) {
  const my = ++vt.outSeq;
  if (vt.outOk === undefined) vt.outOk = outputs.selected;
  setOutputs({ selected: id, error: null });
  try {
    await api.setAudioOutput(id);
    if (my > vt.outOkSeq) { vt.outOk = id; vt.outOkSeq = my; }
    if (my === vt.outSeq && micTest.on) void startMicTest();
  } catch (e) {
    if (my === vt.outSeq) setOutputs({ selected: vt.outOk ?? null, error: `扬声器切换失败：${errorText(e)}` });
  }
}

export function deviceOptions(list: DeviceList): DeviceOption[] {
  const count: Record<string, number> = {};
  for (const d of list.devices) count[d.name] = (count[d.name] ?? 0) + 1;
  const seen: Record<string, number> = {};
  return list.devices.map((d) => {
    const n = (seen[d.name] = (seen[d.name] ?? 0) + 1);
    const label = count[d.name] > 1 ? `${d.name} ${n}` : d.name;
    return { id: d.id, label, title: label, isDefault: d.default };
  });
}

export const selectionMissing = (list: DeviceList) =>
  list.loaded && !list.error && list.selected !== null && !list.devices.some((d) => d.id === list.selected);

export const shownSelection = (list: DeviceList) => (selectionMissing(list) ? null : list.selected);

export function defaultName(list: DeviceList): string {
  return list.devices.find((x) => x.default)?.name ?? "系统默认";
}
