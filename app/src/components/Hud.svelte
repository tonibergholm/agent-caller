<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { InboxView } from "../lib/bindings/InboxView";
  import { MAX_HUD_HEIGHT, awaitingDisplay, outcomeText, privacyPane, refusalText, wantsKey, type Hud, type ProposalView } from "../lib/hud";
  import type { Api } from "../lib/ipc";

  /** acd-client's undo window (spec §8): the bar's full width. */
  const WINDOW_MS = 2000;

  let { api, view = null }: { api: Api; view?: InboxView | null } = $props();

  let hud = $state<Hud>({ state: "hidden" });
  let now = $state(Date.now());
  // The last state shown; older events are dropped (they can arrive late).
  const seen = { seq: 0 };
  // The input id of the state on screen (`HudEvent.id`), sent back with Esc, clicks and digits.
  let shownId = $state<number | null>(null);
  // Listening keeps a step that waits on screen, read-only (plan S7).
  const under = $derived<Hud>(hud.state === "listening" && hud.over ? hud.over : hud);
  const listening = $derived(hud.state === "listening");
  // A block that scrolls, or content taller than the panel can be, hides part
  // of what a "yes" would approve (F1): such a step is not acknowledged, so the
  // app refuses it after its display timeout.
  let tooLong = $state(false);

  // Rejections are dropped silently: the console never sees voice text.
  const quiet = (p: Promise<unknown>) => void p.catch(() => {});

  onMount(() => {
    const offs: (() => void)[] = [];
    let closed = false;
    const keep = (un: () => void) => (closed ? un() : offs.push(un));
    api
      .onHud((e) => {
        if (e.seq <= seen.seq) return;
        seen.seq = e.seq;
        hud = e.hud;
        shownId = e.id;
        tooLong = false;
      })
      .then(keep, () => {});
    api
      .onHudClear((seq) => {
        if (seq !== seen.seq) return; // a stale clear
        hud = { state: "hidden" };
        shownId = null;
      })
      .then(keep, () => {});
    const timer = setInterval(() => (now = Date.now()), 100);
    return () => {
      closed = true;
      offs.forEach((un) => un());
      clearInterval(timer);
    };
  });

  const action = $derived.by(() => {
    if (hud.state !== "countdown" || hud.action_id === null) return null;
    // Copied out of `hud`: TypeScript does not keep the narrowing inside the callback.
    const id = hud.action_id;
    return view?.actions.find((a) => a.id === id) ?? null;
  });
  const remaining = $derived(action ? Math.max(0, action.fires_at_ms - now) : 0);
  const fraction = $derived(Math.min(1, remaining / WINDOW_MS));

  // The panel follows the content's height: the HUD's full height (with
  // any chrome overflowing a panel still too short), less the scrolling
  // body's visible part, plus all of the body's content.
  let main = $state<HTMLElement | null>(null);
  let body = $state<HTMLElement | null>(null);
  const neededHeight = () => (main && body ? main.scrollHeight - body.clientHeight + body.scrollHeight : 0);
  // How long after the resize the viewport may take to show the new size. The
  // app refuses an unacknowledged step after its 1 s display timeout.
  const FIT_WAIT_MS = 400;
  const nextFrame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
  // Everything the user would approve is on screen: the body does not scroll
  // and no block is cut off.
  const showsAll = () =>
    !!body && body.scrollHeight <= body.clientHeight && ![...(main?.querySelectorAll<HTMLElement>(".block") ?? [])].some((b) => b.scrollHeight > b.clientHeight) && !cutSideways();
  // A word that does not wrap runs past the edge: the body and blocks clip it
  // and an option label (`.what`) overflows. Not visible, so not shown.
  const cutSideways = () => [body, ...(main?.querySelectorAll<HTMLElement>(".block, .what") ?? [])].some((e) => !!e && e.scrollWidth > e.clientWidth);

  $effect(() => {
    void hud;
    const seq = seen.seq;
    // A step that waits for input is acknowledged (D22), but only once the
    // whole of it is visible: after the resize took effect, in the real
    // viewport. Two events before one flush acknowledge only the last.
    const id = awaitingDisplay(hud);
    void tick().then(async () => {
      if (!main || !body || seen.seq !== seq) return;
      const needed = neededHeight();
      // A failed resize shows up below as a clipped viewport.
      const fitted = api.voiceHudFit(seq, needed).catch(() => {});
      if (id === null) return;
      if (needed > MAX_HUD_HEIGHT || ![...main.querySelectorAll<HTMLElement>(".block")].every((b) => b.scrollHeight <= b.clientHeight) || cutSideways()) {
        tooLong = true;
        return;
      }
      await fitted;
      const end = Date.now() + FIT_WAIT_MS;
      for (;;) {
        await nextFrame();
        if (seen.seq !== seq || awaitingDisplay(hud) !== id) return;
        if (showsAll()) return void quiet(api.voiceShown(id));
        if (Date.now() >= end) {
          tooLong = true;
          return;
        }
      }
    });
  });

  const confirmStep = (id: number) => quiet(api.voiceConfirm(id));
  // A state without an input id has nothing to cancel: send nothing.
  const cancel = () => {
    if (shownId !== null) quiet(api.voiceCancel(shownId));
  };
  const choose = (choiceId: number, i: number) => quiet(api.voiceChoose(choiceId, i));
  // Stops what the app is saying for the state on screen (plan V12).
  const stopSpeech = () => quiet(api.voiceStopSpeech(seen.seq));

  const summary = $derived.by(() => {
    switch (hud.state) {
      case "confirm":
      case "countdown":
      case "sending":
        return verb(hud.proposal);
      case "which_one":
        return "Which one?";
      default:
        return "";
    }
  });

  function verb(p: ProposalView): string {
    switch (p.action) {
      case "answer":
        return `Answer “${p.option ?? "?"}”`;
      case "answer_text":
        return "Type this answer";
      case "send":
        return "Send this message";
    }
  }

  function key(e: KeyboardEvent) {
    // A held key must not act: only a fresh press confirms or picks (F3).
    // preventDefault too: a focused button would still activate natively.
    if (e.repeat && (e.key === "Enter" || /^[1-9]$/.test(e.key))) return e.preventDefault();
    // Enter on a focused button activates that button natively (Cancel must not confirm).
    if (e.key === "Enter" && e.target instanceof HTMLElement && e.target.closest("button")) return;
    if (!wantsKey(hud) || e.isComposing || e.keyCode === 229 || e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === "Escape" && hud.state === "speaking") {
      e.preventDefault();
      stopSpeech();
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      cancel();
    } else if (e.key === "Enter" && hud.state === "confirm" && !tooLong) {
      e.preventDefault();
      confirmStep(hud.proposal_id);
    } else if (hud.state === "which_one" && /^[1-9]$/.test(e.key)) {
      const i = Number(e.key) - 1;
      if (i < hud.candidates.length) {
        e.preventDefault();
        choose(hud.choice_id, i);
      }
    }
  }
</script>

<svelte:window onkeydown={key} />

{#if hud.state !== "hidden"}
  <main class="hud" data-state={hud.state} aria-label="Voice step" bind:this={main}>
    <p class="sr" aria-live="polite">{summary}</p>
    <div class="body" bind:this={body}>
      {#if hud.state === "listening"}
        <p class="status"><span class="mic live" aria-hidden="true"></span>{hud.partial ? "Listening" : "Listening…"}</p>
        {#if hud.partial}<p class="said live" aria-label="Heard so far">“{hud.partial}”</p>{/if}
      {/if}
      {#if under.state === "thinking"}
        <p class="status"><span class="pulse" aria-hidden="true"></span>Thinking</p>
        <p class="said">“{under.transcript}”</p>
      {:else if under.state === "confirm" || under.state === "countdown" || under.state === "sending"}
        {const p = $derived(under.proposal)}
        <header class="target">
          <span class="agent">{p.target.agent}</span>
          <span class={["machine", { "off-screen": p.target.off_screen }]}>@ {p.target.machine}</span>
          <span class="title" title={p.target.title}>{p.target.title}</span>
          {#if p.target.disambiguator}<span class="which">{p.target.disambiguator}</span>{/if}
        </header>
        <p class="what">{verb(p)}</p>
        {#if p.question}<!-- svelte-ignore a11y_no_noninteractive_tabindex --><pre class="block" tabindex="0" aria-label="Request">{p.question}</pre>{/if}
        {#if p.rule}<p class="label">Always allow, from now on:</p><!-- svelte-ignore a11y_no_noninteractive_tabindex --><pre class="block rule" tabindex="0" aria-label="Rule to remember">{p.rule}</pre>{/if}
        {#if p.text}<!-- svelte-ignore a11y_no_noninteractive_tabindex --><pre class="block payload" tabindex="0" aria-label="Text to send">{p.text}</pre>{/if}
        {#if tooLong}<p class="status error">Too long to show here. Nothing is sent. Answer in the panel.</p>{/if}
        {#if under.state === "sending"}
          <p class="status">{under.too_late_to_cancel ? "Already sent. It can't be undone." : "Sent. Waiting for the result."}</p>
        {/if}
      {:else if under.state === "which_one"}
        {const choiceId = $derived(under.choice_id)}
        <p class="what">Which one?</p>
        <ol class="candidates">
          {#each under.candidates as c, i (c.card)}
            <li>
              <button disabled={listening} onclick={() => choose(choiceId, i)}>
                <kbd>{i + 1}</kbd>
                <span class="agent">{c.agent}</span>
                <span class={["machine", { "off-screen": c.off_screen }]}>@ {c.machine}</span>
                <span class="title" title={c.title}>{c.title}</span>
                {#if c.disambiguator}<span class="which">{c.disambiguator}</span>{/if}
                {#if c.request}<span class="tag">{c.request}</span>{/if}
              </button>
            </li>
          {/each}
        </ol>
      {:else if under.state === "done"}
        <p class="status" aria-live="polite" data-outcome={under.outcome.kind}>{outcomeText(under.outcome)}</p>
      {:else if under.state === "error"}
        {const pane = $derived(privacyPane(under.refusal))}
        <p class="status error" aria-live="polite">{refusalText[under.refusal]}</p>
        {#if under.transcript}<p class="said">“{under.transcript}”</p>{/if}
        {#if pane}<button class="link" onclick={() => quiet(api.openVoicePrivacy(pane))}>Open System Settings</button>{/if}
      {:else if under.state === "speaking"}
        <p class="speech" aria-live="polite">{under.text}</p>
      {/if}
    </div>
    {#if hud.state === "confirm"}
      {const id = $derived(hud.proposal_id)}
      <div class="buttons">
        <button class="primary" disabled={tooLong} onclick={() => confirmStep(id)}>Confirm <kbd>⏎</kbd></button>
        <button onclick={cancel}>Cancel <kbd>Esc</kbd></button>
      </div>
    {:else if hud.state === "countdown"}
      <div class="buttons">
        <button class="undo" onclick={cancel}>
          {#if hud.action_id === null}Starting…{:else if action === null}Sending…{:else}<span aria-hidden="true">Sending in {(remaining / 1000).toFixed(1)}s</span>{/if} · <kbd>Esc</kbd> to cancel
        </button>
      </div>
      {#if hud.action_id !== null}
        <span class="track" aria-hidden="true"><span class="bar" style:width="{fraction * 100}%"></span></span>
      {/if}
    {:else if hud.state === "listening"}
      <div class="buttons"><button onclick={cancel}>Cancel <kbd>Esc</kbd></button></div>
    {:else if hud.state === "which_one" || hud.state === "thinking"}
      <div class="buttons"><button onclick={cancel}>Cancel <kbd>Esc</kbd></button></div>
    {:else if hud.state === "speaking" && hud.audio}
      <div class="buttons"><button onclick={stopSpeech}>Stop <kbd>Esc</kbd></button></div>
    {/if}
  </main>
{/if}

<style>
  .hud {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-height: 100vh;
    box-sizing: border-box;
    padding: 14px 16px 18px;
    overflow: hidden;
    color: var(--text);
    background: var(--glass-strong);
    backdrop-filter: blur(24px);
    border-radius: var(--r);
    box-shadow:
      inset 0 1px 0 rgba(255, 255, 255, 0.12),
      0 0 0 1px rgba(6, 182, 212, 0.4);
  }
  /* Scrolls; the buttons below never do, so Cancel stays reachable. */
  .body {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 8px;
    min-height: 0;
    overflow-y: auto;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .target {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    align-items: baseline;
    min-width: 0;
  }
  .agent {
    font-weight: 600;
  }
  .machine {
    min-width: 0;
    overflow-wrap: anywhere;
    font: 500 11px var(--font-mono);
    color: var(--text-dim);
  }
  /* Tells apart targets that would otherwise look the same. */
  .which {
    min-width: 0;
    overflow-wrap: anywhere;
    font: 500 11px var(--font-mono);
    color: var(--text-muted);
  }
  .machine.off-screen {
    color: var(--amber-text);
  }
  .title {
    min-width: 0;
    overflow-wrap: anywhere;
    color: var(--text-muted);
  }
  .what {
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.015em;
  }
  .label {
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
    font-size: 11px;
    color: var(--amber-text);
  }
  /* The whole payload, scrolling inside its own bounded block. */
  .block {
    flex: none;
    margin: 0;
    max-height: 96px;
    overflow: auto;
    padding: 6px 8px;
    font: 12px/1.3rem var(--font-mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    background: var(--code-bg);
    border-radius: var(--r-sm);
  }
  .rule {
    color: var(--amber-text);
  }
  .said {
    margin: 0;
    color: var(--text-muted);
  }
  .status {
    display: flex;
    gap: 8px;
    align-items: center;
    margin: 0;
    font-weight: 500;
  }
  .status.error {
    color: var(--crimson-text);
  }
  .speech {
    margin: 0;
    font-size: 15px;
    line-height: 1.45rem;
  }
  .buttons {
    display: flex;
    flex: none;
    gap: 8px;
  }
  button {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    padding: 5px 10px;
    font: 500 12px var(--font-sans);
    color: var(--text);
    background: var(--fill-subtle);
    border: 1px solid var(--stroke);
    border-radius: var(--r);
    cursor: pointer;
  }
  button:hover {
    background: var(--fill-hover);
  }
  .primary {
    font-weight: 600;
    color: var(--canvas-deep);
    background: var(--cyan);
    border-color: var(--cyan);
  }
  .undo {
    color: var(--cyan-bright);
    background: var(--cyan-fill);
    border-color: rgba(6, 182, 212, 0.4);
  }
  kbd {
    font: 500 10px/1 var(--font-mono);
    padding: 1px 4px;
    color: rgba(255, 255, 255, 0.5);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: var(--r-sm);
  }
  .candidates {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .candidates button {
    width: 100%;
    text-align: left;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .tag {
    margin-left: auto;
    font: 600 10px var(--font-sans);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--amber-text);
  }
  .track {
    position: absolute;
    inset: auto 0 0 0;
    height: 3px;
    background: var(--canvas-deep);
  }
  .bar {
    display: block;
    height: 100%;
    background: var(--cyan);
    transition: width 120ms linear;
  }
  .mic {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--crimson);
    box-shadow: 0 0 6px rgba(239, 68, 68, 0.6);
  }
  .pulse {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--cyan);
    animation: pulse 1.6s ease-in-out infinite;
  }
  .mic.live {
    animation: pulse 1.2s ease-in-out infinite;
  }
  .said.live {
    color: var(--text-dim);
  }
  .link {
    align-self: flex-start;
  }
  @keyframes pulse {
    50% {
      opacity: 0.3;
    }
  }
</style>
