import { ask, startLibrary, startWorker, stop, stopped } from "./ask.js";
import { Editor, create, isIn } from "./editor.js";
import { largest, pack, unpack } from "./link.js";

const pause = 400;
/** So long after the last letter nobody types any more. */
const rest = 2000;
const mostSteps = 100;

const root = document.documentElement;
const byId = (id) => document.getElementById(id);
const on = (id, kind, work) => byId(id).addEventListener(kind, work);
/** A name with a list behind it. */
const fill = (id, label, options) => {
  const list = byId(id).querySelector("select");
  list.previousElementSibling.textContent = label;
  list.disabled = options.length < 2;
  // with thousands of parts, new entries take Safari seconds
  const old = [...list.options];
  if (old.length === options.length && options.every(([text, value], at) => old[at].value === value && old[at].textContent === text)) {
    list.selectedIndex = Math.max(0, options.findIndex(([, , selected]) => selected));
  } else list.replaceChildren(...options.map(([text, value, selected]) => create("option", { value, selected }, text)));
};
const plural = (count, word) => `${count.toLocaleString("en")} ${word}${count === 1 ? "" : "s"}`;
const sentence = ({ message, hint }) => {
  const words = (hint ? `${message}: ${hint}` : message).replace(/[^.!?]$/, "$&.");
  // the name of a file keeps its first letter
  return /^\S*[./]\S/.test(words) ? words : words.charAt(0).toUpperCase() + words.slice(1);
};

const whole = new Editor(byId("whole"), "Paste your YAML or JSON here, or drop a file.\nIt stays in your browser.");
const part = new Editor(byId("part"));

/** Every file of this visit: its name, its text, and the text that it is compared with. */
const files = [];
let file;
/** What the library said about the file, and its parts as they are now. */
const nothing = { parts: [], findings: [], notes: [], change: null };
let view = nothing;
let open = null;

/** Until the library has read the new text, the old part stays on the screen. */
const forget = () => {
  stop();
  Object.assign(todo, { look: false, back: false, part: false });
  view = nothing;
  open = null;
  part.field.readOnly = true;
};
const showNothing = () => {
  forget();
  hideCause();
  showOpen();
  showWhole(view);
};

// ---- steps back, over both sheets and all parts

/** Changed parts that are not in the file yet, because they are broken or the library still reads. */
const unsent = () => [...(file.unsent ?? []), ...view.parts.filter(({ text, sent }) => text !== sent).map(({ name, text, broken }) => [name, { text, broken }])];

const state = (cursor) => ({
  text: whole.text,
  isWindows: file.isWindows,
  before: file.before,
  at: file.at ?? (view.at || undefined),
  part: file.part,
  unsent: unsent(),
  cursor,
});

/** The last change: in which text and line, and when. */
let typed = {};

const remember = (cursor) => {
  file.steps.push(state(cursor));
  if (file.steps.length > mostSteps) file.steps.shift();
  file.undone = [];
};

/** Typing without a pause is one step, and so is everything else that changes a text. */
const beforeChange = (editor) => (kind, [start, end]) => {
  const time = performance.now();
  const isTyped = !/From|By|repair/.test(kind);
  if (!isTyped || typed.editor !== editor || time - typed.time > 1000) remember({ isPart: editor === part, start, end });
  typed = isTyped ? { editor, time } : {};
};
const afterChange = (editor) => {
  if (typed.editor) typed.line = editor.line;
  if (file.link) showLink("");
  dropCause();
  // the text does not jump while somebody works on it
  if (!cause.hidden) cause.style.height = `${cause.offsetHeight}px`;
  for (const button of cause.querySelectorAll("button")) button.disabled = true;
  if (isRepairing) stop();
  say("");
};

const step = (isBack) => {
  const last = (isBack ? file?.steps : file?.undone)?.pop();
  if (!last) return;
  const { isPart } = last.cursor;
  const { selectionStart: start, selectionEnd: end } = (isPart ? part : whole).field;
  (isBack ? file.undone : file.steps).push(state({ isPart, start, end }));
  Object.assign(file, last);
  if (file.link) showLink("");
  read();
  if (!isPart) whole.select(last.cursor.start, last.cursor.end);
};
for (const editor of [whole, part]) {
  editor.onbefore = beforeChange(editor);
  editor.onstep = step;
}

// ---- the library does one thing at a time, and always with the newest text

const todo = { look: false, back: false, part: false };
let isReady = false;
let isBusy = false;
let slow;
const showBusy = (isShown) => {
  clearTimeout(slow);
  if (isShown) {
    slow = setTimeout(() => {
      byId("busy").hidden = false;
      if (open) return;
      // the old part and the old numbers belong to another text
      showOpen();
      byId("changes").hidden = byId("traps").hidden = true;
    }, pause);
  } else byId("busy").hidden = true;
};

const want = (job) => {
  todo[job] = true;
  work();
};

const jobs = { look: () => look(), back: () => putBack(), part: () => showPart() };
const work = async () => {
  if (isBusy || !isReady) return;
  isBusy = true;
  showBusy(true);
  for (let job; (job = Object.keys(jobs).find((job) => todo[job])); ) {
    try {
      await jobs[job]();
    } catch (error) {
      if (error === stopped) {
        if (view !== nothing) todo[job] = true;
        continue;
      }
      console.error(error);
      file.unsent = unsent();
      showNothing();
      notify("This text was too much for the page. The program takes larger ones.");
    }
  }
  showBusy(false);
  isBusy = false;
};

/** What somebody has just typed into a part is in the file a moment later. */
const settled = async () => {
  while (isBusy) await new Promise((resolve) => setTimeout(resolve, 20));
};

const look = async () => {
  todo.look = false;
  const { text } = whole;
  const answer = await ask("look", text, file.name, file.before || text, file.at ?? (view.at || undefined));
  if (todo.look) return;
  const isNew = view === nothing;
  whole.isBroken = Boolean(answer.broken);
  if (answer.broken) {
    todo.back = todo.part = false;
    showWhole(answer);
    part.field.readOnly = true;
    return later(() => {
      open = null;
      showOpen();
      showCause(answer.broken);
    });
  }
  // a part that could not be put back yet stays as it is
  const kept = new Map(view.at === answer.at || isNew ? unsent() : []);
  file.unsent = undefined;
  view = { ...answer, base: text, parts: answer.files ?? [] };
  for (const made of view.parts) {
    made.sent = made.text;
    made.before ??= made.text;
    if (kept.has(made.name)) Object.assign(made, kept.get(made.name));
    if (made.text !== made.sent) todo.back = true;
  }
  const { parts, change } = view;
  open = parts.find((made) => holds(made, file.line)) ?? parts.find(({ name }) => name === file.part) ?? parts.find(isLong) ?? parts[0] ?? null;
  const { cursor } = file;
  file.line = file.cursor = undefined;
  hideCause();
  showOpen();
  if (!open && text.trim()) later(() => showCause(answer.refused));
  showWhole(view);
  say(change ? `${file.name}: ${change.summary}.` : isNew && open ? `${file.name}: ${plural(parts.length, "part")}.` : "");
  // after a step back in the file its cursor counts
  if (isNew && open?.lines && cursor?.isPart !== false) whole.reveal(change?.new.map(([line]) => line).find((line) => holds(open, line)) ?? open.lines[0]);
  if (cursor?.isPart) part.select(cursor.start, cursor.end);
};

const showPart = async () => {
  todo.part = false;
  const made = open;
  if (made?.kind !== "yaml") return part.show({});
  const answer = await ask("part", made.text, made.before);
  if (todo.look || open !== made || part.text !== made.text) return;
  made.broken = answer.broken;
  part.isBroken = Boolean(answer.broken);
  part.show({ ...answer, traps: answer.findings, mistake: answer.broken });
};

const putBack = async () => {
  todo.back = false;
  const { parts, base, at } = view;
  await showPart();
  if (todo.look || todo.back) return;
  const stuck = parts.find((made) => made.broken);
  if (stuck) return later(() => stuck.broken && showCause(stuck.broken, stuck));
  const changed = parts.filter(({ text, sent }) => text !== sent);
  const answer = await ask("putBack", base, file.before || base, at, parts.map(({ kind, name, text }) => ({ kind, name, text })));
  if (todo.look || todo.back) return;
  if (answer.refused) return later(() => showCause(answer.refused, parts.find(({ name }) => name === answer.part)));
  hideCause();
  const count = whole.lineCount;
  whole.text = answer.text;
  for (const made of parts) made.sent = made.text;
  if (changed.length > 1) todo.look = true;
  else if (changed.length) moveLines(changed[0], whole.lineCount - count);
  view = { ...view, ...answer, notes: [] };
  showWhole(view);
  if (answer.change) say(`${file.name}: ${answer.change.summary}.`);
  const now = open.lines?.[0] + part.line;
  const near = answer.change?.new.map(([line]) => line).filter((line) => holds(open, line)) ?? [];
  if (near.length && document.activeElement === part.field) whole.reveal(near.reduce((one, two) => (Math.abs(two - now) < Math.abs(one - now) ? two : one)));
};

/** Only this part has more or fewer lines than before. */
const moveLines = (changed, by) => {
  for (const { lines } of view.parts) if (lines?.[0] > changed.lines[0]) lines.forEach((line, end) => (lines[end] = line + by));
  changed.lines[1] = Math.max(changed.lines[0], changed.lines[1] + by);
};

// ---- the whole file

const holds = ({ lines }, line) => isIn(lines, line);
/** Its value has several lines. */
const isLong = ({ text }) => text.split("\n").filter((line) => /^\s*[^\s#]/.test(line)).length > 1;

const showWhole = (answer) => {
  const { change, findings, notes, remark } = answer;
  const names = answer.broken ? [] : view.parts.filter(({ lines }) => lines).map(({ lines, shown }) => [lines[0], shown]);
  whole.show({ ...answer, traps: findings, mistake: answer.broken, notes: [...notes.map((note) => ({ ...note, message: sentence(note) })), ...(remark ? [remark] : [])], names });
  whole.open = (!answer.broken && open?.lines) || null;
  byId("changes").hidden = !change;
  const pieces = change?.summary.split(/(?=, )/) ?? [];
  // the first piece is never cut, and on a phone it has no " line"
  byId("changes").style.setProperty("--first", pieces[0]?.length);
  byId("changes").style.setProperty("--long", pieces[0]?.match(/ lines?|$/)[0].length);
  byId("changes").replaceChildren(...pieces.map((words) => create("span", {}, ...words.split(/( lines?)/).map((word) => (word.startsWith(" line") ? create("span", { className: "long" }, word) : word)))));
  byId("traps").hidden = !findings.length && !remark;
  byId("traps").textContent = findings.length ? plural(findings.length, "trap") : "template";
  const commands = [view.apart, ...(change ? [view.back] : [])];
  byId("command").firstElementChild.replaceChildren(...commands.map((words) => create("button", { type: "button", title: "Copy" }, words ?? "")));
};

/** Goes to the next place after the cursor, and from the last one to the first. */
const goToNext = (places) => whole.select(...(places.find(([start]) => start > whole.field.selectionStart) ?? places[0]));
on("changes", "click", () => {
  if (!view.change) return;
  const lines = [...view.change.new, ...view.change.old].map(([line]) => whole.startOf(line));
  goToNext(lines.sort((one, two) => one - two).map((start) => [start]));
});
on("traps", "click", () => {
  const { findings, remark } = view;
  goToNext(findings.length ? findings.map(({ start, end }) => [start, end]) : [[whole.startOf(remark?.line ?? 1)]]);
});

const partAt = (line) => (whole.isBroken ? undefined : view.parts.find((made) => holds(made, line)));
whole.linesAt = (line) => partAt(line)?.lines;
whole.onplace = (line, words) => {
  if (line !== typed.line) hurry();
  const made = partAt(line);
  const isOther = made && made !== open;
  if (isOther) choose(made);
  if (made) part.reveal(Math.min(Math.max(line - made.lines[0], 1), part.lineCount));
  if (isOther || words) say([...(isOther ? [`${made.shown}.`] : []), words].join(" "));
};
part.onplace = (line, words) => {
  if (line !== typed.line) hurry();
  if (words) say(words);
};

whole.onchange = (text, replacedBy) => {
  afterChange(whole);
  if (replacedBy) {
    Object.assign(file, { before: replacedBy.startsWith("insertFrom") ? text : "", at: undefined, part: undefined, isWindows: false, unsent: undefined });
    forget();
  }
  notify(text.length > largest ? tooLarge("This text", text.length) : "");
  if (text.length > largest) showNothing();
  else want("look");
};

// ---- the open part

const showOpen = () => {
  const { parts, places, at, folder } = view;
  const nameOf = ({ shown, kind }) => (kind === "folder" ? `${shown}/` : shown);
  byId("path").hidden = part.box.hidden = !open;
  byId("command").hidden = !open || !view.apart;
  byId("link").hidden = !whole.text.trim();
  if (!open) return;
  file.part = open.name;
  fill("place", folder, places.map(({ path, shown }) => [shown || "top level", path, path === at]));
  fill("names", nameOf(open), parts.map((made) => [nameOf(made), made.name, made === open]));
  part.label = `${nameOf(open)}, a part of ${file.name}`;
  part.field.readOnly = open.kind === "folder";
  if (part.text !== open.text) {
    part.show({});
    part.text = open.text;
    part.box.scrollTo(0, 0);
  }
  todo.part = true;
};

const choose = (made) => {
  open = made;
  typed = {};
  showOpen();
  whole.open = made.lines ?? null;
  // a mistake in another part is said in a different way
  want(view.parts.some(({ broken }) => broken) ? "back" : "part");
};

on("names", "change", async ({ target: { value } }) => {
  if (view === nothing) await settled();
  const made = view.parts.find(({ name }) => name === value);
  if (!made) return;
  choose(made);
  if (open.lines) whole.reveal(open.lines[0]);
});
on("place", "change", async ({ target: { value } }) => {
  await settled();
  // a broken part would be lost
  if (unsent().length) remember({ isPart: true, start: 0, end: 0 });
  file.at = value;
  if (file.link) showLink("");
  want("look");
});

part.onchange = (text) => {
  afterChange(part);
  open.text = text;
  file.before ||= view.base;
  want("back");
};

// ---- mistakes and their possible repairs

const cause = byId("cause");
/** What is shown when nobody types any more. */
let due, timer, turn = 0;
const dropCause = () => {
  clearTimeout(timer);
  due = undefined;
  turn++;
};
const later = (work) => {
  dropCause();
  due = work;
  timer = setTimeout(hurry, typed.time ? typed.time + rest - performance.now() : 0);
};
/** Somebody who goes on elsewhere wants to know at once what is wrong. */
const hurry = () => {
  clearTimeout(timer);
  typed = {};
  const work = due;
  due = undefined;
  work?.();
};
addEventListener("focusout", hurry);

let isRepairing = false;
const hideCause = () => {
  dropCause();
  cause.hidden = true;
  cause.style.height = "";
};

/** What is wrong and how to repair it. Without a part it is about the whole file. */
const showCause = async (problem, made) => {
  const editor = made ? part : whole;
  const isHere = !made || made === open;
  const { text } = editor;
  const now = ++turn;
  const show = (problem, repairs = []) => {
    const about = (one) => {
      const go = create("button", { type: "button" }, isHere ? `line ${one.line}` : `${made.shown}, line ${one.line}`);
      go.addEventListener("click", () => {
        if (!isHere) choose(made);
        editor.select(one.start);
      });
      return create("p", {}, ...(one.line ? [go, " "] : []), sentence(one));
    };
    say(`${problem.line ? `Line ${problem.line}: ` : ""}${sentence(problem)}`);
    cause.replaceChildren(about(problem), ...repairs.flatMap((repair, number) => showRepair(repair, number, editor, about)));
    cause.hidden = false;
    if (!isHere || !problem.line) return;
    if (!made) whole.open = [problem.line, problem.line];
    editor.markMistake(problem);
    if (document.activeElement !== editor.field) editor.reveal(problem.line);
  };
  if (!isHere || !problem.line) return show(problem);
  isRepairing = true;
  const asked = ask("repairs", text).then(
    (repairs) => () => show(repairs.length ? { ...repairs[0].causes[0], hint: "" } : problem, repairs),
    () => () => show(problem),
  );
  asked.then(() => (isRepairing = false));
  const first = await Promise.race([asked, new Promise((resolve) => setTimeout(resolve, pause))]);
  if (turn !== now) return;
  if (first) return first();
  show(problem);
  const last = await asked;
  if (turn === now) last();
};

const showRepair = ({ causes, text, rows }, number, editor, about) => {
  const said = causes.slice(number ? 0 : 1).map((one) => about({ ...one, hint: "" }));
  const lines = rows.map((row) => {
    if (row === null) return create("p", {}, "…");
    if (typeof row === "number") return create("p", {}, `and ${plural(row, "more line")}`);
    const [side, line, pieces] = row;
    const words = pieces.map(([piece, isChanged]) => (isChanged ? create("mark", {}, piece) : piece));
    return create("div", { className: `row ${{ "-": "minus", "+": "plus" }[side] ?? ""}` }, create("span", {}, side), create("span", {}, ...words));
  });
  const use = create("button", { type: "button" }, "Repair it");
  use.addEventListener("click", () => {
    file.line = causes[0].line;
    editor.replace(text);
  });
  return [...said, ...lines, use];
};

// ---- files

/** Puts the text of the current file on the page. */
const read = () => {
  forget();
  hideCause();
  notify("");
  typed = {};
  whole.text = file.text;
  want("look");
};

const show = (wanted) => {
  if (file) Object.assign(file, state());
  file = wanted;
  fill("file", file.name, [...files.map((one, number) => [one.name, number, one === file]), ["New file", files.length, false]]);
  whole.label = `${file.name}, the whole file`;
  showLink(file.link);
  read();
  whole.open = null;
  whole.field.setSelectionRange(0, 0);
  whole.box.scrollTo(0, 0);
};

/** The page works with simple line breaks, and `outside` gives a file its own ones back. */
const add = ({ text: given, ...more }) => {
  const text = given.replace(/\r\n?/g, "\n");
  const isWindows = text !== given && text.replaceAll("\n", "\r\n") === given;
  files.push({ steps: [], undone: [], ...more, before: more.before ?? text, text, isWindows, isMixed: text !== given && !isWindows });
  return files.at(-1);
};
const outside = () => (file.isWindows ? whole.text.replaceAll("\n", "\r\n") : whole.text);

on("file", "change", ({ target: { value } }) => {
  show(files[value] ?? add({ name: "new.yml", text: "" }));
  if (!file.text) whole.field.focus();
});

const tooLarge = (name, size) => `${name} has ${(size / 1e6).toFixed(1)} MB, and this page takes files up to ${largest / 1e6} MB. The program takes larger ones.`;

const takeFile = async (given) => {
  if (given.size > largest) return notify(tooLarge(given.name, given.size));
  if (/\.toml$/i.test(given.name)) return notify(`${given.name} is TOML, and this page takes only YAML and JSON. The program can change TOML files.`);
  let text;
  try {
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(await given.arrayBuffer());
  } catch {
    return notify(`${given.name} is not UTF-8 text, so it cannot be read. Save it as UTF-8.`);
  }
  show(add({ name: given.name, text }));
  if (file.isMixed) notify("This file has two kinds of line endings. Here they are all the same, the program keeps them.");
};

on("open", "click", () => byId("chooser").click());
on("chooser", "change", ({ target }) => {
  if (target.files[0]) takeFile(target.files[0]);
  target.value = "";
});

const isDrag = (event) => {
  const hasFiles = event.dataTransfer?.types.includes("Files");
  if (hasFiles) event.preventDefault();
  root.classList.toggle("dropping", Boolean(hasFiles) && event.type === "dragover");
  return hasFiles;
};
addEventListener("dragover", isDrag);
addEventListener("dragleave", (event) => event.relatedTarget ?? root.classList.remove("dropping"));
addEventListener("drop", async (event) => {
  if (isDrag(event)) for (const given of [...event.dataTransfer.files]) await takeFile(given);
});

// ---- the rest of the page

const notify = (text) => {
  byId("notice").textContent = text;
  byId("notice").hidden = !text;
  if (text) say(text);
};

/** For screen readers, but not while somebody types. */
let sayTimer;
const say = (text) => {
  clearTimeout(sayTimer);
  sayTimer = setTimeout(() => (byId("status").textContent = text), pause);
};

/** What stands on a button that says "Copied" for a moment. */
const labels = new WeakMap();
const copy = async ({ target: button }, make) => {
  const label = button.textContent === "Copied" ? labels.get(button) : button.textContent;
  labels.set(button, label);
  const text = settled().then(() => make(label));
  const given = text.then((words) => new Blob([words], { type: "text/plain" }));
  // the browser can look at it after it has failed
  given.catch(() => undefined);
  try {
    // Safari only allows this right after the click, so the text comes later
    await navigator.clipboard.write([new ClipboardItem({ "text/plain": given })]);
    button.textContent = "Copied";
    say("Copied.");
    setTimeout(() => button.textContent === "Copied" && (button.textContent = label), 1200);
  } catch {
    notify(await text.then(() => "The browser does not allow copying. Select the text and copy it yourself.", ({ message }) => message));
  }
};
on("copy", "click", (event) => copy(event, outside));
on("command", "click", (event) => event.target.localName === "button" && copy(event, (command) => command));
on("link", "click", (event) =>
  copy(event, async () => {
    const { name, before, known, part } = file;
    // nobody expects the words that were there before in a link
    const packed = await pack({ name, text: outside(), before: before === known ? before : undefined, at: view.at, part });
    if (!packed) throw new Error("This file is too long for a link.");
    showLink(packed);
    return location.href;
  }),
);

/** The address only has a link as long as the text is the one of the link. */
const showLink = (link) => {
  file.link = link;
  history.replaceState(null, "", link ? `#${link}` : location.pathname + location.search);
};

const openLink = async (link) => {
  if (!link) return;
  const given = await unpack(link);
  if (given) return show(add({ ...given, known: given.before, link }));
  showLink(file.link);
  notify("This link is not complete. Ask for it again.");
};
// before there is a file, the start looks at the address
addEventListener("hashchange", () => file && openLink(location.hash.slice(1)));

/** What this page has read or written last. The start page has a playground too, and its files are the same ones. */
let stored = null;
/** The files stay in this tab when the page is loaded again, without the steps back. */
const keep = () => {
  if (!file) return;
  const kept = files.map((one) => ({ ...one, ...(one === file && state()), steps: [], undone: [] }));
  try {
    if (sessionStorage.getItem("files") !== stored) return;
    stored = null;
    sessionStorage.removeItem("files");
    const now = JSON.stringify([files.indexOf(file), kept]);
    sessionStorage.setItem("files", now);
    stored = now;
  } catch {
    // too many large files, or a browser without storage
  }
};
const kept = () => {
  try {
    stored = sessionStorage.getItem("files");
    return JSON.parse(stored);
  } catch {
    return null;
  }
};
// a page from the memory of the browser can have older files
addEventListener("pageshow", ({ persisted }) => {
  try {
    if (persisted && sessionStorage.getItem("files") !== stored) location.reload();
  } catch {
    // a browser without storage has nothing newer
  }
});
addEventListener("pagehide", keep);
document.addEventListener("visibilitychange", () => document.hidden && keep());

const theme = document.querySelector("header select");
if (theme) {
  theme.value = root.dataset.theme ?? "auto";
  // a page from the memory of the browser does not know what was chosen after it
  const follow = () => {
    theme.value = localStorage.getItem("starlight-theme") || "auto";
    theme.dispatchEvent(new Event("change"));
  };
  addEventListener("pageshow", ({ persisted }) => persisted && follow());
  theme.addEventListener("change", () => {
    const value = theme.value === "auto" ? "" : theme.value;
    if (value) root.dataset.theme = value;
    else delete root.dataset.theme;
    localStorage.setItem("starlight-theme", value);
  });
  // chosen in the page around this one, or in another tab
  addEventListener("storage", ({ key }) => key === "starlight-theme" && follow());
  try {
    // or while this page was still loading
    if ((localStorage.getItem("starlight-theme") || "") !== (root.dataset.theme ?? "")) follow();
  } catch {
    // a browser without storage follows the system
  }
}

// a frame around the whole field only helps people who use the keyboard
addEventListener("keydown", ({ key }) => key === "Tab" && root.classList.add("keys"));
addEventListener("keydown", (event) => {
  if (!(event.ctrlKey || event.metaKey) || event.altKey || !/^[yz]$/i.test(event.key)) return;
  event.preventDefault();
  step(event.key.toLowerCase() === "z" && !event.shiftKey);
});
addEventListener("pointerdown", () => root.classList.remove("keys"));

// iPhones put their keyboard over the page
visualViewport?.addEventListener("resize", () => {
  if (visualViewport.scale !== 1) return;
  root.style.setProperty("--view", `${visualViewport.height}px`);
  scrollTo(0, 0);
});

// ---- the start loads everything, so that the page needs no connection later

const load = async (address) => {
  const answer = await fetch(new URL(address, import.meta.url));
  if (!answer.ok) throw new Error(`${address}: ${answer.status}`);
  return answer;
};

const start = async () => {
  showBusy(true);
  const library = load("confq.wasm").then((answer) => answer.arrayBuffer());
  startWorker();
  const [number, before] = kept() ?? [0];
  if (before) files.push(...before);
  else {
    const names = ["compose.yml", "kubernetes.yml", "broken.yml"];
    const texts = await Promise.all(names.map(async (name) => (await load(`examples/${name}`)).text()));
    names.forEach((name, number) => add({ name, text: texts[number], known: texts[number] }));
    files[0].text = files[0].text.replace("nginx:1.27", "nginx:1.29");
  }
  const link = location.hash.slice(1);
  show(files[number]);
  if (link !== file.link) await openLink(link);
  document.querySelector("main").classList.add("ready");
  await startLibrary(await library);
  isReady = true;
  work();
};

start().catch((error) => {
  console.error(error);
  showBusy(false);
  notify("The page could not be loaded completely. Load it again, or try another browser.");
});
