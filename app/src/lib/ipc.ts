import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { InboxView } from "./bindings/InboxView";
import type { MachineEntryView } from "./bindings/MachineEntryView";
import type { HudEvent } from "./hud";
import type { PermissionKind, Presentation, VoiceSettings, VoiceStatus } from "./voice";

/** macOS notification permission for this app (`notify.rs`). */
export type NotificationAuthorization = "granted" | "denied" | "not_determined" | "unavailable";

/** What a pairing line on the clipboard would add: no token (security review F9). */
export interface PairingPreview {
  host: string;
  port: number;
  pin: string;
}

export interface Api {
  pick(cardKey: string, requestId: string, optionId: string, revision: number): Promise<void>;
  reply(cardKey: string, text: string): Promise<string>;
  /** A typed answer to a free-text request; starts the undo countdown. */
  answerText(cardKey: string, requestId: string, revision: number, text: string): Promise<string>;
  cancel(actionId: string): Promise<boolean>;
  /** Atomic backend cancel of the newest countdown (D9). */
  escape(): Promise<boolean>;
  markSeen(cardKey: string): Promise<void>;
  /** Opens the card's agent in its source app (T3 Code). */
  openSource(cardKey: string): Promise<void>;
  setShowIdle(on: boolean): Promise<void>;
  setShowSubagents(on: boolean): Promise<void>;
  setShowHookOnly(on: boolean): Promise<void>;
  hide(): Promise<void>;
  openSettings(): Promise<void>;
  listMachines(): Promise<MachineEntryView[]>;
  /** Reads the clipboard and says what it would pair; saves nothing. */
  previewPairingFromClipboard(): Promise<PairingPreview>;
  /** Pairs the clipboard line, only while it is still the one `shown`. */
  importPairingFromClipboard(shown: PairingPreview): Promise<MachineEntryView>;
  renameMachine(key: string, name: string): Promise<void>;
  removeMachine(key: string): Promise<void>;
  retryMachine(key: string): Promise<void>;
  getHotkey(): Promise<string>;
  setHotkey(hotkey: string): Promise<void>;
  notificationAuthorization(): Promise<NotificationAuthorization>;
  /** Asks macOS for permission, then reports the state. */
  requestNotificationAuthorization(): Promise<NotificationAuthorization>;
  getView(): Promise<InboxView>;
  onView(cb: (v: InboxView) => void): Promise<() => void>;
  onShown(cb: () => void): Promise<() => void>;
  /** The panel's presentation state for voice (spec §4.3). */
  publishPresentation(p: Presentation): Promise<void>;
  /** The step-1 stand-in for speech: typed text as a transcript. */
  voiceTextInput(text: string): Promise<void>;
  getVoiceSettings(): Promise<VoiceSettings>;
  setVoiceSettings(s: VoiceSettings): Promise<VoiceSettings>;
  onVoiceSettings(cb: (s: VoiceSettings) => void): Promise<() => void>;
  onVoiceSelect(cb: (cardKey: string) => void): Promise<() => void>;
  onHud(cb: (e: HudEvent) => void): Promise<() => void>;
  onHudClear(cb: (seq: number) => void): Promise<() => void>;
  /** The HUD rendered this proposal (D22). */
  voiceShown(proposalId: number): Promise<void>;
  voiceConfirm(proposalId: number): Promise<void>;
  /** `choiceId` is the `id` of the which-one state the digit or click was for. */
  voiceChoose(choiceId: number, index: number): Promise<void>;
  /** `id` is the `id` of the shown state; states without one send no cancel. */
  voiceCancel(id: number): Promise<void>;
  voiceStopSpeech(seq: number): Promise<void>;
  /** The content height in CSS px of HUD state `seq`; the panel fits it. */
  voiceHudFit(seq: number, height: number): Promise<void>;
  /** Spike probe step (plan Task 1A); the report arrives through `onVoiceProbe`. */
  voiceProbe(step: number): Promise<void>;
  /** Opens the System Settings pane for one permission (plan S19). */
  openVoicePrivacy(kind: PermissionKind): Promise<void>;
  getVoiceStatus(): Promise<VoiceStatus>;
  /** The app says the status changed; fetch it again. */
  onVoiceStatus(cb: () => void): Promise<() => void>;
  requestVoicePermission(kind: PermissionKind): Promise<void>;
  installSpeechAssets(): Promise<void>;
  onVoiceProbe(cb: (report: string) => void): Promise<() => void>;
}

export const tauriApi: Api = {
  pick: (cardKey, requestId, optionId, revision) =>
    invoke("pick_option", { cardKey, requestId, optionId, revision }),
  reply: (cardKey, text) => invoke("send_reply", { cardKey, text }),
  answerText: (cardKey, requestId, revision, text) =>
    invoke("answer_text", { cardKey, requestId, revision, text }),
  cancel: (actionId) => invoke("cancel_action", { actionId }),
  escape: () => invoke("escape"),
  markSeen: (cardKey) => invoke("mark_seen", { cardKey }),
  openSource: (cardKey) => invoke("open_source", { cardKey }),
  setShowIdle: (on) => invoke("set_show_idle", { on }),
  setShowSubagents: (on) => invoke("set_show_subagents", { on }),
  setShowHookOnly: (on) => invoke("set_show_hook_only", { on }),
  hide: () => invoke("hide_panel"),
  openSettings: () => invoke("open_settings"),
  listMachines: () => invoke("list_machines"),
  previewPairingFromClipboard: () => invoke("preview_pairing_from_clipboard"),
  importPairingFromClipboard: (shown) => invoke("import_pairing_from_clipboard", { shown }),
  renameMachine: (key, name) => invoke("rename_machine", { key, name }),
  removeMachine: (key) => invoke("remove_machine", { key }),
  retryMachine: (key) => invoke("retry_machine", { key }),
  getHotkey: () => invoke("get_hotkey"),
  setHotkey: (hotkey) => invoke("set_hotkey", { hotkey }),
  notificationAuthorization: () => invoke("notification_authorization"),
  requestNotificationAuthorization: () => invoke("request_notification_authorization"),
  getView: () => invoke("get_view"),
  onView: (cb) => listen<InboxView>("inbox://view", (e) => cb(e.payload)),
  onShown: (cb) => listen("panel://shown", () => cb()),
  publishPresentation: (presentation) => invoke("voice_publish_presentation", { presentation }),
  voiceTextInput: (text) => invoke("voice_text_input", { text }),
  getVoiceSettings: () => invoke("voice_get_settings"),
  setVoiceSettings: (s) => invoke("voice_set_settings", { settings: s }),
  onVoiceSettings: (cb) => listen<VoiceSettings>("voice://settings", (e) => cb(e.payload)),
  onVoiceSelect: (cb) => listen<string>("voice://select", (e) => cb(e.payload)),
  onHud: (cb) => listen<HudEvent>("voice://hud", (e) => cb(e.payload)),
  onHudClear: (cb) => listen<number>("voice://hud-clear", (e) => cb(e.payload)),
  voiceShown: (proposalId) => invoke("voice_shown", { proposalId }),
  voiceConfirm: (proposalId) => invoke("voice_confirm", { proposalId }),
  voiceChoose: (choiceId, index) => invoke("voice_choose", { choiceId, index }),
  voiceCancel: (id) => invoke("voice_cancel", { id }),
  voiceStopSpeech: (seq) => invoke("voice_stop_speech", { seq }),
  voiceHudFit: (seq, height) => invoke("voice_hud_fit", { seq, height }),
  voiceProbe: (step) => invoke("voice_probe", { step }),
  openVoicePrivacy: (kind) => invoke("voice_open_privacy", { kind }),
  getVoiceStatus: () => invoke("voice_status"),
  onVoiceStatus: (cb) => listen("voice://status", () => cb()),
  requestVoicePermission: (kind) => invoke("voice_request_permission", { kind }),
  installSpeechAssets: () => invoke("voice_install_assets"),
  onVoiceProbe: (cb) => listen<string>("voice://probe", (e) => cb(e.payload)),
};
