import { cleanup, render, screen } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import Card from "./Card.svelte";
import { card } from "../lib/fixtures";
import cardSource from "./Card.svelte?raw";

afterEach(cleanup);

const props = (c: ReturnType<typeof card>, now = 0) => ({
  card: c,
  selected: false,
  now,
  onpick: () => {},
  oncancel: () => {},
});

test("card_renders_hostile_text_as_text", () => {
  const evil = '<img src=x onerror="window.pwned=1">\u001b[31mred';
  const c = card({ key: "m/x", answerable: false });
  c.agent.title = evil;
  c.agent.pending = { ...c.agent.pending!, kind: "blocked_unparsed", answer_path: "none", detail: evil, raw_screen: evil };
  const { container } = render(Card, props(c));
  expect(container.querySelector("img")).toBeNull();
  expect(container.textContent).toContain('<img src=x onerror="window.pwned=1">');
  expect(screen.getByText(/answer in terminal/i)).toBeTruthy();
  expect(container.querySelector("pre")?.textContent).toContain("onerror");
});

test("offline and syncing cards are greyed with no option buttons", () => {
  const off = card({ key: "m/x", live: false, offline_since_ms: Date.parse("2026-10-08T10:00:00Z"), answerable: false });
  const { container } = render(Card, props(off, Date.parse("2026-10-08T10:05:00Z")));
  expect(container.firstElementChild?.classList.contains("offline")).toBe(true);
  expect(container.textContent).toMatch(/offline since 5 min ago/i);
  expect(container.querySelectorAll("button.option").length).toBe(0);
});

test("a syncing card says connecting and has no buttons", () => {
  const c = card({ key: "m/x", live: false, offline_since_ms: null, answerable: true, selectable_options: ["allow"] });
  const { container } = render(Card, props(c));
  expect(container.textContent).toContain("connecting…");
  expect(container.querySelectorAll("button").length).toBe(0);
});

test("allow_always shows the exact rule during its countdown", () => {
  const c = card({
    key: "m/x",
    answerable: true,
    selectable_options: ["always"],
    action: { id: "a1", card_key: "m/x", label: "Yes, always", detail: "Bash(npm test:*)", fires_at_ms: 2000 },
  });
  const { container } = render(Card, props(c, 1000));
  expect(container.textContent).toContain("Bash(npm test:*)");
  expect(container.textContent).toMatch(/sending “yes, always”\s*1\.0s/i);
});

test("the countdown never goes below zero and a click cancels it", async () => {
  const oncancel = vi.fn();
  const c = card({
    key: "m/x",
    action: { id: "a1", card_key: "m/x", label: "Yes", detail: null, fires_at_ms: 1000 },
  });
  render(Card, { ...props(c, 5000), oncancel });
  const bar = screen.getByRole("button", { name: /sending “yes”\s*0\.0s/i });
  await userEvent.click(bar);
  expect(oncancel).toHaveBeenCalledWith("a1");
});

test("notice and spinner render", () => {
  const c = card({ key: "m/x", busy: true, notice: { tone: "warning", text: "Check the terminal" } });
  const { container } = render(Card, props(c));
  expect(container.querySelector("[role=status]")?.textContent).toContain("Check the terminal");
  expect(container.querySelector(".spinner")).not.toBeNull();
});

test("answerable cards show numbered option buttons; unsupported ones are disabled", async () => {
  const onpick = vi.fn();
  const c = card({ key: "m/x", answerable: true, selectable_options: ["allow", "deny"] });
  render(Card, { ...props(c), onpick });
  const buttons = screen.getAllByRole("button");
  expect(buttons.map((b) => b.textContent?.replace(/\s+/g, " ").trim())).toEqual([
    "1 Yes",
    "2 No",
    "3 Yes, always Bash(npm test:*)",
    "4 ?",
  ]);
  expect((buttons[2] as HTMLButtonElement).disabled).toBe(true);
  expect(buttons[3].getAttribute("title")).toBe("Not supported here");
  await userEvent.click(buttons[1]);
  expect(onpick).toHaveBeenCalledWith("deny", c.agent.pending!.id, 1);
});

test("a question whose detail is its text shows that text once", () => {
  const c = card({ key: "m/x", answerable: true });
  c.agent.pending = {
    ...c.agent.pending!,
    kind: "question",
    detail: "Which branch?",
    questions: [{ id: "q", header: null, text: "Which branch?", multi_select: false, options: [] }],
  };
  const { container } = render(Card, props(c));
  expect(screen.getAllByText("Which branch?").length).toBe(1);
  expect([...container.querySelectorAll(".question p")].map((p) => p.textContent)).toEqual(["Which branch?"]);
  expect(container.querySelector(".detail")).toBeNull();
});

test("a question text that differs from the detail is still shown", () => {
  const c = card({ key: "m/x", answerable: true });
  c.agent.pending = {
    ...c.agent.pending!,
    kind: "question",
    detail: "The question could not be read.",
    questions: [{ id: "q", header: null, text: "Which branch?", multi_select: false, options: [] }],
  };
  const { container } = render(Card, props(c));
  expect([...container.querySelectorAll(".question p")].map((p) => p.textContent)).toEqual([
    "The question could not be read.",
    "Which branch?",
  ]);
});

test("a question with an empty detail falls back to the question text", () => {
  const c = card({ key: "m/x", answerable: true });
  c.agent.pending = {
    ...c.agent.pending!,
    kind: "question",
    detail: "",
    questions: [{ id: "q", header: null, text: "Which branch?", multi_select: false, options: [] }],
  };
  render(Card, props(c));
  expect(screen.getAllByText("Which branch?").length).toBe(1);
});

test("a read-only T3 request says to answer in T3", () => {
  const c = card({ key: "m/x", answerable: false });
  c.agent.source = "t3";
  c.agent.pending = { ...c.agent.pending!, answer_path: "none" };
  const { container } = render(Card, props(c));
  expect(screen.getByText("Answer in T3")).toBeTruthy();
  expect(container.textContent).not.toMatch(/answer in terminal/i);
});

test.each(["herdr", "hooks", "unknown"] as const)("a read-only %s request says to answer in the terminal", (source) => {
  const c = card({ key: "m/x", answerable: false });
  c.agent.source = source;
  c.agent.pending = { ...c.agent.pending!, answer_path: "none" };
  const { container } = render(Card, props(c));
  expect(screen.getByText("Answer in terminal")).toBeTruthy();
  expect(container.textContent).not.toMatch(/answer in t3/i);
});

test("an offline card still shows the request but no options, countdown or terminal hint", () => {
  const c = card({
    key: "m/x",
    live: false,
    offline_since_ms: 0,
    answerable: true,
    selectable_options: ["allow"],
    action: { id: "a1", card_key: "m/x", label: "Yes", detail: null, fires_at_ms: 5000 },
  });
  c.agent.pending = { ...c.agent.pending!, kind: "blocked_unparsed", raw_screen: "SCREEN TEXT" };
  const { container } = render(Card, props(c, 1000));
  expect(screen.getByText("Run npm test?")).toBeTruthy();
  expect(screen.getByText("Bash(npm test)")).toBeTruthy();
  expect(container.querySelector("pre")?.textContent).toBe("SCREEN TEXT");
  expect(container.querySelector("button.undo")).toBeNull();
  expect(container.querySelectorAll("button").length).toBe(0);
  expect(container.textContent).not.toMatch(/answer in terminal/i);
});

test.each([
  ["herdr", "Answer in terminal"],
  ["t3", "Answer in T3"],
] as const)("a needs-you %s card with no request still says where to answer", (source, hint) => {
  const c = card({ key: "m/x", answerable: false });
  c.agent.source = source;
  c.agent.pending = null;
  const { container } = render(Card, props(c));
  expect(screen.getByText(hint)).toBeTruthy();
  expect(container.querySelectorAll("button").length).toBe(0);
});

test("an offline needs-you card with no request shows no answer hint", () => {
  const c = card({ key: "m/x", live: false, offline_since_ms: 0, answerable: false });
  c.agent.pending = null;
  const { container } = render(Card, props(c, 1000));
  expect(container.textContent).not.toMatch(/answer in/i);
});

test("answer in terminal is not shown while busy or answering", () => {
  const busy = render(Card, props(card({ key: "m/x", busy: true })));
  expect(busy.container.textContent).not.toMatch(/answer in terminal/i);
  cleanup();
  const c = card({ key: "m/y" });
  c.agent.pending = { ...c.agent.pending!, status: "answering" };
  const r = render(Card, props(c));
  expect(r.container.textContent).not.toMatch(/answer in terminal/i);
});

test("reply and mark-seen are buttons that call back, shown only when the card allows them", async () => {
  const onreply = vi.fn();
  const onmarkseen = vi.fn();
  const both = card({ key: "m/x", can_reply: true, can_mark_seen: true });
  const r = render(Card, { ...props(both), onreply, onmarkseen });
  await userEvent.click(screen.getByRole("button", { name: /reply/i }));
  await userEvent.click(screen.getByRole("button", { name: /mark seen/i }));
  expect(onreply).toHaveBeenCalledOnce();
  expect(onmarkseen).toHaveBeenCalledOnce();
  r.unmount();
  const none = render(Card, props(card({ key: "m/x" })));
  expect(none.container.querySelector(".more-actions")).toBeNull();
});

test("a multi-line detail renders one hanging-indent block per logical line", () => {
  const c = card({ key: "m/x" });
  const long = `echo a${" ".repeat(300)}b`;
  c.agent.pending = { ...c.agent.pending!, detail: `$ echo hello\n> ${long}\n"run_in_background": true` };
  const { container } = render(Card, props(c));
  const lines = Array.from(container.querySelectorAll(".detail > .line")).map((e) => e.textContent);
  expect(lines).toEqual(["$ echo hello", `> ${long}`, '"run_in_background": true']);
  // jsdom applies no component styles, so check the stylesheet source.
  const css = cardSource;
  const rule = css.match(/\.detail \.line\s*\{([^}]*)\}/)?.[1] ?? "";
  expect(rule).toMatch(/white-space:\s*pre-wrap/);
  expect(rule).toMatch(/padding-left:\s*2ch/);
  expect(rule).toMatch(/text-indent:\s*-2ch/);
  expect(css).toMatch(/\.detail\s*\{[^}]*var\(--font-mono\)/);
});

test.each([
  ["herdr", "herdr"],
  ["t3", "T3"],
  ["hooks", "hooks"],
  ["unknown", "unknown"],
] as const)("the %s source is shown as a badge in the meta line", (source, text) => {
  const c = card({ key: "m/x" });
  c.agent.source = source;
  const { container } = render(Card, props(c));
  const badge = container.querySelector(".meta .source");
  expect(badge?.textContent).toBe(text);
  expect(badge?.getAttribute("data-source")).toBe(source);
  expect(container.querySelector(".meta")?.textContent).toContain("Studio");
});

test.each([
  ["Bash", "BASH APPROVAL"],
  ["Edit", "EDIT APPROVAL"],
  ["Waiting for input in the terminal", "APPROVAL"],
  ["T3 request: command_execution_approval", "APPROVAL"],
] as const)("a permission titled %j is tagged %j", (title, tag) => {
  const c = card({ key: "m/x" });
  c.agent.pending = { ...c.agent.pending!, title };
  const { container } = render(Card, props(c));
  expect(container.querySelector(".meta .tag")?.textContent).toBe(tag);
});

test("a tool-name title is not repeated as a reason line; a sentence title is", () => {
  const tool = card({ key: "m/x" });
  tool.agent.pending = { ...tool.agent.pending!, title: "Bash" };
  const a = render(Card, props(tool));
  expect(a.container.querySelector(".reason")).toBeNull();
  a.unmount();
  const sentence = card({ key: "m/y" });
  const b = render(Card, props(sentence));
  expect(b.container.querySelector(".reason")?.textContent).toBe("Run npm test?");
});

test("a Codex Reason line reads as prose above the command block", () => {
  const c = card({ key: "m/x" });
  c.agent.pending = { ...c.agent.pending!, title: "Bash", detail: "Reason: needs the network\n$ curl example.com" };
  const { container } = render(Card, props(c));
  expect(container.querySelector(".reason")?.textContent).toBe("Reason: needs the network");
  expect([...container.querySelectorAll(".detail > .line")].map((e) => e.textContent)).toEqual(["$ curl example.com"]);
});

test("a question is tagged QUESTION and its text is not monospace", () => {
  const c = card({ key: "m/x", answerable: true });
  c.agent.pending = {
    ...c.agent.pending!,
    kind: "question",
    title: "Branch",
    detail: "Which branch?",
    questions: [{ id: "q", header: "Branch", text: "Which branch?", multi_select: false, options: [] }],
  };
  const { container } = render(Card, props(c));
  expect(container.querySelector(".tag")?.textContent).toBe("QUESTION");
  expect(container.querySelector(".qhead")?.textContent).toBe("Branch");
  expect(container.querySelector(".detail")).toBeNull();
});

test("the age comes from opened_at and is omitted when there is none", () => {
  const opened = Date.parse("2026-10-08T10:00:00Z");
  const c = card({ key: "m/x" });
  const r = render(Card, props(c, opened + 12_000));
  expect(r.container.querySelector("time")?.textContent).toBe("12s ago");
  r.unmount();
  const bad = card({ key: "m/y" });
  bad.agent.pending = { ...bad.agent.pending!, opened_at: "" };
  const r2 = render(Card, props(bad, opened));
  expect(r2.container.querySelector("time")).toBeNull();
});

test("the project is shown by name with the full directory in a tooltip", () => {
  const c = card({ key: "m/x" });
  const { container } = render(Card, props(c));
  const project = container.querySelector(".meta .project");
  expect(project?.textContent).toBe("app");
  expect(project?.getAttribute("title")).toBe("/work/app");
  expect(container.querySelector(".meta")?.textContent).not.toContain("/work/app");
});

test("the first sendable allow option is primary and deny is destructive", () => {
  const c = card({ key: "m/x", answerable: true, selectable_options: ["allow", "deny", "always"] });
  const { container } = render(Card, props(c));
  const [yes, no, always] = [...container.querySelectorAll("button.option")];
  expect(yes.classList.contains("primary")).toBe(true);
  expect(no.classList.contains("deny")).toBe(true);
  expect(always.classList.contains("primary")).toBe(false);
});

test("a long question is clamped with Show more, and Show less folds it back", async () => {
  const sh = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollHeight");
  const ch = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientHeight");
  Object.defineProperty(HTMLElement.prototype, "scrollHeight", { configurable: true, get: () => 200 });
  Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 60 });
  try {
    const c = card({ key: "m/x", answerable: true });
    c.agent.pending = { ...c.agent.pending!, kind: "question", detail: "A very long question", questions: null };
    const { container } = render(Card, props(c));
    expect(container.querySelector(".question")?.classList.contains("clamped")).toBe(true);
    await userEvent.click(await screen.findByRole("button", { name: "Show more" }));
    expect(container.querySelector(".question")?.classList.contains("clamped")).toBe(false);
    await userEvent.click(screen.getByRole("button", { name: "Show less" }));
    expect(container.querySelector(".question")?.classList.contains("clamped")).toBe(true);
  } finally {
    if (sh) Object.defineProperty(HTMLElement.prototype, "scrollHeight", sh);
    else delete (HTMLElement.prototype as unknown as Record<string, unknown>).scrollHeight;
    if (ch) Object.defineProperty(HTMLElement.prototype, "clientHeight", ch);
    else delete (HTMLElement.prototype as unknown as Record<string, unknown>).clientHeight;
  }
});

test("a short question has no Show more", () => {
  const c = card({ key: "m/x", answerable: true });
  c.agent.pending = { ...c.agent.pending!, kind: "question", detail: "Short?", questions: null };
  render(Card, props(c));
  expect(screen.queryByRole("button", { name: /show (more|less)/i })).toBeNull();
});

test("a free-text card shows the input; others do not", () => {
  const free = card({ key: "m/x", answerable: true, free_text_answerable: true });
  free.agent.pending = { ...free.agent.pending!, kind: "question", options: [], free_text: true };
  const a = render(Card, props(free));
  const box = a.container.querySelector("textarea");
  expect(box?.getAttribute("placeholder")).toBe("Type an answer…");
  expect(box?.getAttribute("data-field")).toBe("answer");
  a.unmount();
  const plain = render(Card, props(card({ key: "m/y", answerable: true, selectable_options: ["allow"] })));
  expect(plain.container.querySelector("textarea")).toBeNull();
});

test("the countdown shows a progress bar that shrinks, and Esc to undo", () => {
  const c = card({
    key: "m/x",
    action: { id: "a1", card_key: "m/x", label: "Yes", detail: null, fires_at_ms: 2000 },
  });
  const full = render(Card, props(c, 0));
  expect(full.container.querySelector(".bar")?.getAttribute("style")).toContain("width: 100%");
  expect(full.container.querySelector(".undo")?.textContent).toContain("Esc");
  expect(full.container.querySelector(".undo")?.textContent).toContain("to undo");
  full.unmount();
  const half = render(Card, props(c, 1000));
  expect(half.container.querySelector(".bar")?.getAttribute("style")).toContain("width: 50%");
  half.unmount();
  const done = render(Card, props(c, 5000));
  expect(done.container.querySelector(".bar")?.getAttribute("style")).toContain("width: 0%");
});

test("a subagent card shows a subagent badge and its parent's title; a main one does not", () => {
  const sub = card({ key: "m/s" });
  sub.agent.role = "subagent";
  sub.agent.parent_title = "Plan the rollout";
  const a = render(Card, props(sub));
  expect(a.container.querySelector(".meta .subagent")?.textContent).toBe("subagent");
  expect(a.container.querySelector(".meta .parent")?.textContent).toBe("↳ Plan the rollout");
  a.unmount();
  const noParent = card({ key: "m/t" });
  noParent.agent.role = "subagent";
  const b = render(Card, props(noParent));
  expect(b.container.querySelector(".meta .subagent")).not.toBeNull();
  expect(b.container.querySelector(".meta .parent")).toBeNull();
  b.unmount();
  const main = render(Card, props(card({ key: "m/u" })));
  expect(main.container.querySelector(".subagent")).toBeNull();
});

test("an offline card dims its content but not the offline note", () => {
  const css = cardSource.match(/<style>[\s\S]*<\/style>/)![0];
  expect(css).toMatch(/\.card\.offline > :not\(\.offline-note\)[^{]*\{[^}]*opacity:\s*0\.5/);
  expect(css).not.toMatch(/\.card\.offline\s*\{[^}]*opacity/);
});

function external() {
  const c = card({ key: "m/x", answerable: true, selectable_options: ["approve", "abandon"] });
  c.agent.source = "external";
  c.agent.title = "native autopilot";
  c.agent.pending = {
    ...c.agent.pending!,
    kind: "question",
    answer_path: "external",
    title: "ENG-12 parked",
    detail: "Repair exhausted",
    questions: [{ id: "q1", header: "Parked", text: "What now?", multi_select: false, options: [] }],
    options: [
      { id: "approve", label: "Approve", description: null, effect: "choose" },
      { id: "abandon", label: "Abandon", description: null, effect: "choose", confirm: true },
    ],
  };
  return c;
}

test("an external card names the producer as its source and asks with the item title", () => {
  const { container } = render(Card, props(external()));
  expect(container.querySelector(".source")?.textContent).toBe("native autopilot");
  expect(container.querySelector(".title")?.textContent?.trim()).toBe("ENG-12 parked");
});

test("a read-only external request says where to answer", () => {
  const c = external();
  c.answerable = false;
  c.agent.pending = { ...c.agent.pending!, answer_path: "none" };
  const { container } = render(Card, props(c));
  expect(screen.getByText("Answer in native autopilot")).toBeTruthy();
  expect(container.textContent).not.toMatch(/answer in terminal/i);
});

test("an option that needs confirmation arms on the first tap and sends on the second", async () => {
  const onpick = vi.fn();
  const onarm = vi.fn();
  const c = external();
  const base = { ...props(c), onpick, onarm };
  const { unmount } = render(Card, base);
  await userEvent.click(screen.getByRole("button", { name: /abandon/i }));
  expect(onarm).toHaveBeenCalledWith("abandon", c.agent.pending!.id, 1);
  expect(onpick).not.toHaveBeenCalled();
  unmount();

  render(Card, { ...base, armed: "abandon" });
  const armed = screen.getByRole("button", { name: /tap again to abandon/i });
  await userEvent.click(armed);
  expect(onpick).toHaveBeenCalledWith("abandon", c.agent.pending!.id, 1);
});

test("an option without confirm sends on the first tap", async () => {
  const onpick = vi.fn();
  const onarm = vi.fn();
  render(Card, { ...props(external()), onpick, onarm });
  await userEvent.click(screen.getByRole("button", { name: /approve/i }));
  expect(onpick).toHaveBeenCalledTimes(1);
  expect(onarm).not.toHaveBeenCalled();
});

test("an external question takes a typed answer when free text is on", () => {
  const c = external();
  c.free_text_answerable = true;
  const { container } = render(Card, props(c));
  expect(container.querySelector("textarea[data-field=answer]")).not.toBeNull();
});

test("a resolved notice shows the producer's message", () => {
  const c = external();
  c.notice = { tone: "warning", text: "The plan changed. Review it again." };
  const { container } = render(Card, props(c));
  expect(container.querySelector("[role=status]")?.textContent).toContain("The plan changed. Review it again.");
});

test("a lingering external card shows its notice and no place to answer", () => {
  const c = external();
  c.answerable = false;
  c.agent.pending = null;
  c.notice = { tone: "warning", text: "crashed mid-action" };
  const { container } = render(Card, props(c));
  expect(container.querySelector(".readonly")).toBeNull();
  expect(container.querySelector("[role=status]")?.textContent).toContain("crashed mid-action");
});

test("a non-external card without a request still points to the terminal", () => {
  const c = card({ key: "m/x" });
  c.agent.pending = null;
  render(Card, props(c));
  expect(screen.getByText("Answer in terminal")).toBeTruthy();
});

const bashCard = (evidence?: { type: "command"; command: string; cwd: string }[]) => {
  const c = card({ key: "m/x", answerable: true, selectable_options: ["allow", "deny"] });
  c.agent.pending = { ...c.agent.pending!, title: "Bash", detail: "$ npm test\n> && npm run lint\n\"timeout\": 1000", evidence };
  return c;
};

test("the agent and command directories are labelled separately even when equal", () => {
  for (const cwd of ["/work/app", "/other/app"]) {
    const c = bashCard([{ type: "command", command: "npm test\n&& npm run lint", cwd }]);
    const { container, unmount } = render(Card, props(c));
    expect(container.querySelector(".cwd-path")?.textContent).toBe(cwd);
    expect(container.querySelector(".path")?.textContent).toBe("Agent /work/app");
    unmount();
  }
});

test("command evidence puts the cwd on the command it belongs to", () => {
  const { container } = render(Card, props(bashCard([{ type: "command", command: "npm test\n&& npm run lint", cwd: "/srv/app" }])));
  const block = container.querySelector(".detail")!;
  expect(block.querySelector(".cwd")?.textContent).toBe("cwd/srv/app");
  // The command is shown once, with every other argument, and the answers are unchanged.
  expect(block.textContent?.match(/npm test/g)?.length).toBe(1);
  expect(block.textContent).toContain('"timeout": 1000');
  expect(container.querySelectorAll("button.option:not(:disabled)").length).toBe(2);
});

test("evidence that does not match the detail, or none at all, shows the detail alone", () => {
  for (const ev of [undefined, [], [{ type: "command" as const, command: "npm test", cwd: "/elsewhere" }]]) {
    const { container } = render(Card, props(bashCard(ev)));
    expect(container.querySelector(".cwd")).toBeNull();
    expect(container.querySelector(".detail")?.textContent).toContain("npm test");
    cleanup();
  }
});

test("an answer on its way waits for the agent to confirm it", () => {
  const c = card({ key: "m/x", busy: true });
  c.agent.pending = { ...c.agent.pending!, status: "answering" };
  render(Card, props(c));
  expect(screen.getByRole("status").textContent).toBe("Sent. Waiting for the agent to confirm.");
  expect(screen.queryByText(/confirmed\b/i)).toBeNull();
});

test("a T3 input wait directs the user to T3 without assuming the daemon hosts it", () => {
  const c = card({ key: "m/x" });
  c.agent = { ...c.agent, source: "t3", pending: null, waiting_on: "gcloud auth login", can_send: false };
  const { container } = render(Card, props(c));
  expect(container.querySelector(".waiting")?.textContent).toBe("Waiting on you gcloud auth login");
  expect(screen.getByText("Find this thread in T3 by its title.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /reply|open in t3/i })).toBeNull();
  expect(container.querySelectorAll("button.option").length).toBe(0);
  cleanup();
  c.agent = { ...c.agent, title: "" };
  render(Card, props(c));
  expect(screen.getByText("Find the task waiting for you in T3.")).toBeTruthy();
  // Without the field (older daemons) the card reads as before.
  cleanup();
  c.agent = { ...c.agent, waiting_on: undefined };
  render(Card, props(c));
  expect(screen.getByText("Answer in T3")).toBeTruthy();
});

test("a T3 card with a link offers Open in T3; one without does not", async () => {
  const onopen = vi.fn();
  const c = card({ key: "m/x" });
  c.agent = { ...c.agent, source: "t3", pending: null, waiting_on: "gcloud auth login", open: { type: "t3_thread", environment_id: "env", thread_id: "t" } };
  render(Card, { ...props(c), onopen });
  expect(screen.getByText("Continue in T3")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: /open in t3/i }));
  expect(onopen).toHaveBeenCalled();
  cleanup();
  c.agent = { ...c.agent, open: undefined };
  render(Card, props(c));
  expect(screen.queryByRole("button", { name: /open in t3/i })).toBeNull();
});
