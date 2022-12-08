import { Editor } from "./editor.js";

const largest = 1_000_000;
const pause = 400;
const mostNames = 300;

const byId = (id) => document.getElementById(id);
const plural = (count, word) => `${count.toLocaleString("en")} ${word}${count === 1 ? "" : "s"}`;
const withHint = ({ message, hint }) => (hint ? `${message}: ${hint}` : message);
const create = (name, properties = {}, ...content) => {
  const made = Object.assign(document.createElement(name), properties);
  made.append(...content);
  return made;
};

// ---- the library, in a worker of its own

/** A worker from a blob keeps the rules of this page, so it cannot reach any other address either. */
const startWorker = () => {
  const source = `import ${JSON.stringify(new URL("worker.js", import.meta.url).href)};`;
  const address = URL.createObjectURL(new Blob([source], { type: "text/javascript" }));
  return new Worker(address, { type: "module" });
};

const waiting = new Map();
let worker, questions = 0;
let isReady = false;

const ask = (kind, texts, transfer) =>
  new Promise((resolve, reject) => {
    questions++;
    waiting.set(questions, { resolve, reject });
    worker.postMessage({ id: questions, kind, texts }, transfer);
  });

// ---- what the page knows

/** The file as it was when it was taken apart. Changed parts are always put back into this text. */
const file = { name: "compose.yml", base: "", at: "" };
let parts = [];
let chosen = 0;
let seen = null;
let isChangedInParts = false;
/** The text before something other than typing replaced it. */
let before = null;

const whole = new Editor(byId("whole"), {
  label: "The whole file",
  placeholder: "Paste your YAML here, or drop a file on the page.",
  describedBy: "whole-counts",
});
const part = new Editor(byId("part"), { label: "The part", placeholder: "", describedBy: "summary" });

// ---- one question after the other, and only for the newest text

let isWorking = false;
let wanted = null;

const work = async () => {
  if (isWorking || !isReady) return;
  isWorking = true;
  while (wanted) {
    const job = wanted;
    wanted = null;
    const patience = setTimeout(() => (byId("busy").hidden = false), pause);
    try {
      await job(() => wanted === null);
    } catch (error) {
      console.error(error);
      showNotice("This text was too much for the page. The program takes larger ones.", false);
    } finally {
      clearTimeout(patience);
      byId("busy").hidden = true;
    }
  }
  isWorking = false;
};

const want = (job) => {
  wanted = job;
  work();
};

/** Reads the whole file again and takes it apart. */
const lookAgain = () => {
  const { text } = whole;
  clearTimeout(repairTimer);
  want(async (isNewest) => {
    const answer = await ask("look", [text, file.name, file.at]);
    if (!isNewest()) return;
    showWhole(text, answer);
    if (parts[chosen] && !answer.broken) await colourPart(isNewest);
  });
};

const colourPart = async (isNewest) => {
  const selected = parts[chosen];
  const { text } = selected;
  if (selected.kind !== "yaml") {
    part.show({});
    return null;
  }
  const answer = await ask("colours", [text]);
  if (isNewest() && parts[chosen] === selected && part.text === text) {
    part.show({ colours: answer.colours, marks: mistake(answer.broken, text) });
  }
  return answer.broken;
};

/** Puts the parts back into the file. */
const putBack = () => {
  const selected = parts[chosen];
  clearTimeout(repairTimer);
  want(async (isNewest) => {
    const given = parts.map(({ kind, name, text }) => ({ kind, name, text }));
    const broken = await colourPart(isNewest);
    if (!isNewest()) return;
    const answer = broken ? { refused: broken } : await ask("putBack", [file.base, file.at, given]);
    if (isNewest() && parts[chosen] === selected) showChanges(answer, broken);
  });
};

// ---- the whole file

const mistake = (broken, text) => {
  if (!broken) return [];
  const end = text.indexOf("\n", broken.start);
  const start = Math.min(broken.start, Math.max(0, text.length - 1));
  return [{ start, end: Math.max(start + 1, end < 0 ? text.length : end), kind: "mistake" }];
};

const showWhole = (text, answer) => {
  seen = answer;
  isChangedInParts = false;
  file.base = text;
  file.at = answer.at;
  const marks = answer.findings.map(({ start, end }) => ({ start, end, kind: "trap" }));
  whole.show({ colours: answer.colours, marks: [...marks, ...mistake(answer.broken, text)] });
  whole.isBroken = Boolean(answer.broken);
  showCounts(answer.findings, answer.broken);
  showTraps(answer.findings);
  showText(byId("remark"), answer.broken ? "" : answer.remark);
  showParts(answer);
  if (answer.broken) repairTimer = setTimeout(() => showBroken(byId("whole-broken"), answer.broken, whole), pause);
  else byId("whole-broken").hidden = true;
};

const showText = (place, text) => {
  place.textContent = text ?? "";
  place.hidden = !text;
};

const showCounts = (findings, broken, summary) => {
  const counts = [];
  if (broken) counts.push(create("span", { className: "wrong" }, `mistake in line ${broken.line}`));
  if (summary) counts.push(create("span", { className: "good" }, summary.split(", ")[0]));
  if (findings.length) counts.push(create("span", { className: "trapped" }, plural(findings.length, "trap")));
  counts.push(create("span", {}, plural(whole.lineCount, "line")));
  byId("whole-counts").replaceChildren(...counts.flatMap((count) => [count, " "]));
};

const showTraps = (findings) => {
  const box = byId("traps");
  const most = 100;
  box.hidden = findings.length === 0;
  box.querySelector("h3").textContent = plural(findings.length, "trap") + (findings.length > most ? `, the first ${most}` : "");
  box.querySelector("ol").replaceChildren(
    ...findings.slice(0, most).map(({ line, start, end, message, fix, rule }) => {
      const go = create("button", { type: "button", className: "small" }, `line ${line}`);
      go.addEventListener("click", () => whole.select(start, end));
      return create("li", {}, go, create("p", {}, message, " ", fix, " ", create("span", { className: "faint" }, rule)));
    }),
  );
};

// ---- a mistake and its possible repairs

let repairTimer;

const showRows = (box, rows) => {
  const lines = rows.map((row) => {
    if (row === null) return create("p", {}, "…");
    if (typeof row === "number") return create("p", {}, `and ${plural(row, "more line")}`);
    const [side, number, pieces] = row;
    const text = pieces.map(([piece, isChanged]) => (isChanged ? create("mark", {}, piece) : piece));
    const className = { "-": "minus", "+": "plus", " ": "" }[side];
    return create("div", { className }, create("span", {}, String(number)), create("span", {}, side), create("span", {}, ...text));
  });
  box.classList.add("rows");
  box.replaceChildren(...lines);
};

const showBroken = async (box, broken, editor) => {
  const { text } = editor;
  const go = create("button", { type: "button", className: "small" }, `line ${broken.line}`);
  go.addEventListener("click", () => editor.select(broken.start));
  box.replaceChildren(create("h3", {}, go, broken.message));
  const hint = create("p", {}, broken.hint);
  if (broken.hint) box.append(hint);
  box.hidden = false;
  say(`Line ${broken.line}: ${withHint(broken)}`);
  want(async (isNewest) => {
    const repairs = await ask("repairs", [text]);
    if (!isNewest() || editor.text !== text || !repairs.length) return;
    hint.remove();
    const [{ causes }] = repairs;
    go.textContent = `line ${causes[0].line}`;
    box.querySelector("h3").replaceChildren(go, causes[0].message);
    repairs.forEach((repair, number) => box.append(showRepair(repair, number, editor)));
    say(`Line ${causes[0].line}: ${causes[0].message}. ${plural(repairs.length, "possible repair")} below the text.`);
  });
};

const showRepair = ({ causes, text, rows }, number, editor) => {
  const box = create("div", { className: "repair" });
  const name = number ? "Another possible repair" : "Possible repair";
  if (causes.length === 1) {
    const place = number ? `, line ${causes[0].line}` : "";
    box.append(create("p", {}, `${name}${place}: ${causes[0].hint}`));
  } else {
    const list = causes.map(({ line, message, hint }) => create("li", {}, `line ${line}, ${message}: ${hint}`));
    box.append(create("p", {}, `${name} of ${causes.length} mistakes:`), create("ul", {}, ...list));
  }
  const changes = create("div");
  showRows(changes, rows);
  const use = create("button", { type: "button" }, "Put it into the text");
  use.addEventListener("click", () => {
    if (editor === whole) replace(text, file.name, "The repair is in the text. Look at it, it is only a guess.");
    else changePart(text);
    editor.field.focus();
  });
  box.append(changes, use);
  return box;
};

// ---- the parts

const showParts = (answer) => {
  const { files, places, refused, broken, folder } = answer;
  const message = byId("parts-message");
  const isStale = Boolean(broken) && parts.length > 0;
  message.classList.toggle("stale", isStale);
  byId("parts").hidden = !files && !isStale;
  part.isLocked = isStale;
  showPlaces(broken ? [] : places, answer.at);
  byId("parts-counts").replaceChildren(create("span", {}, files ? `${plural(files.length, "file")} in ${folder}/` : ""));
  if (broken) {
    showText(message, isStale ? `These are from before the mistake in line ${broken.line}.` : "The file cannot be read, so it has no parts yet.");
    return;
  }
  if (!files) {
    parts = [];
    const isEmpty = whole.text.trim() === "";
    showText(message, isEmpty ? "As soon as there is a file, its parts stand here." : `${withHint(refused)}.`);
    return;
  }
  showText(message, "");
  const name = parts[chosen]?.name;
  parts = files.map((made) => ({ ...made, original: made.text }));
  chosen = Math.max(0, parts.findIndex((made) => made.name === name));
  showNames();
  showPart();
  const notes = [...new Set(answer.notes)];
  byId("notes").hidden = notes.length === 0;
  byId("notes").querySelector("ul").replaceChildren(...notes.slice(0, 20).map((note) => create("li", {}, note)));
  byId("apart").textContent = answer.apart;
  byId("back").textContent = answer.back;
  showNothingChanged();
};

const showPlaces = (places, at) => {
  const label = byId("place");
  label.hidden = places.length < 2;
  const options = places.map(({ path, shown, entries }) => {
    const words = `${shown || "the top"}, ${entries === 1 ? "1 entry" : `${entries} entries`}`;
    return create("option", { value: path, selected: path === at }, words);
  });
  label.querySelector("select").replaceChildren(...options);
};

const showNames = () => {
  const names = parts.slice(0, mostNames).map(({ shown, kind }, number) => {
    const tab = create("button", { type: "button", id: `name-${number}`, role: "tab" }, kind === "folder" ? `${shown}/` : shown);
    tab.setAttribute("aria-controls", "panel");
    tab.addEventListener("click", () => choose(number));
    return tab;
  });
  if (parts.length > mostNames) names.push(create("span", { className: "faint" }, `and ${plural(parts.length - mostNames, "more file")}`));
  byId("names").replaceChildren(...names);
};

/** Marks the chosen name and the ones with a change. */
const markNames = () => {
  byId("names").querySelectorAll("[role=tab]").forEach((tab, number) => {
    const isChosen = number === chosen;
    tab.ariaSelected = String(isChosen);
    tab.tabIndex = isChosen ? 0 : -1;
    const isChanged = parts[number].text !== parts[number].original;
    const sign = tab.querySelector(".sign");
    if (isChanged && !sign) tab.append(create("span", { className: "sign" }, " changed"));
    if (!isChanged) sign?.remove();
  });
  byId("panel").setAttribute("aria-labelledby", `name-${chosen}`);
};

const showPart = () => {
  const { text, shown, kind } = parts[chosen];
  part.text = text;
  part.label = kind === "folder" ? `${shown}, an empty folder` : shown;
  part.isLocked = kind === "folder";
  markNames();
};

const choose = (number) => {
  if (number === chosen) return;
  chosen = number;
  byId("part-broken").hidden = true;
  part.show({});
  showPart();
  byId("part").scrollTo(0, 0);
  if (isChangedInParts) putBack();
  else want((isNewest) => colourPart(isNewest));
};

const changePart = (text) => {
  parts[chosen].text = text;
  part.text = text;
  isChangedInParts = true;
  forgetBefore();
  markNames();
  putBack();
};

const showNothingChanged = () => {
  const summary = byId("summary");
  summary.className = "none";
  summary.textContent = "Nothing yet. Change something in a part, and the changed lines stand here.";
  byId("changes").replaceChildren();
  byId("part-broken").hidden = true;
  part.isBroken = false;
};

const showChanges = (answer, broken) => {
  const box = byId("part-broken");
  part.isBroken = Boolean(broken);
  if (answer.refused) {
    const { line } = answer.refused;
    byId("summary").className = "none";
    byId("summary").textContent = broken
      ? `The part has a mistake in line ${line}, so the file stays as it is.`
      : `${withHint(answer.refused)}. The file stays as it is.`;
    byId("changes").replaceChildren();
    box.hidden = true;
    if (broken) repairTimer = setTimeout(() => showBroken(box, broken, part), pause);
    return;
  }
  box.hidden = true;
  whole.text = answer.text;
  whole.show({
    colours: answer.colours,
    marks: answer.findings.map(({ start, end }) => ({ start, end, kind: "trap" })),
    changed: answer.changed,
  });
  if (answer.changed.length) whole.reveal(answer.changed[0][0]);
  const isSame = answer.text === file.base;
  showCounts(answer.findings, null, isSame ? "" : answer.summary);
  showTraps(answer.findings);
  if (isSame) {
    showNothingChanged();
    return;
  }
  byId("summary").className = "";
  byId("summary").textContent = `${answer.summary}.`;
  showRows(byId("changes"), answer.rows);
  say(`${file.name}: ${answer.summary}.`);
};

// ---- texts that do not come from typing

const notice = byId("notice");

const showNotice = (text, hasWayBack) => {
  notice.hidden = !text;
  notice.querySelector("span").textContent = text;
  // it keeps its room, so that nothing moves while somebody types
  notice.querySelector("button").style.visibility = hasWayBack ? "" : "hidden";
};

const forgetBefore = () => {
  before = null;
  notice.querySelector("button").style.visibility = "hidden";
};

/** Gives the page another text, with a way back to the one before. */
const replace = (text, name, words) => {
  const last = { text: whole.text, name: file.name, at: file.at };
  show(text, name, name === file.name ? file.at : "");
  before = last.text.trim() && last.text !== text ? last : null;
  showNotice(words, before !== null);
};

const show = (text, name, at) => {
  if (name !== file.name) parts = [];
  Object.assign(file, { name, at });
  chosen = parts.length ? chosen : 0;
  for (const place of document.querySelectorAll(".file-name")) place.textContent = name;
  whole.label = `${name}, the whole file`;
  whole.text = text;
  byId("whole-broken").hidden = true;
  for (const button of byId("examples").querySelectorAll("button")) button.ariaPressed = "false";
  lookAgain();
};

notice.querySelector("button").addEventListener("click", () => {
  const { text, name, at } = before;
  before = null;
  showNotice("", false);
  show(text, name, at);
  whole.field.focus();
});

const examples = {
  compose: { name: "compose.yml", at: "services" },
  kubernetes: { name: "shop.yml", at: "" },
  broken: { name: "release.yml", at: "" },
};

const showExample = (button) => {
  const { name, at, text } = examples[button.dataset.example];
  const last = { text: whole.text, name: file.name, at: file.at };
  const isTyped = last.text.trim() && !Object.values(examples).some((example) => example.text === last.text);
  show(text, name, at);
  before = isTyped ? last : null;
  showNotice(isTyped ? `This is ${name} from the examples.` : "", isTyped);
  button.ariaPressed = "true";
  byId("whole").scrollTo(0, 0);
};

const tooLarge = (name, size) =>
  `${name} has ${(size / 1e6).toFixed(1)} MB, and this page takes files up to ${largest / 1e6} MB. The program takes larger ones.`;

const takeFile = async (given, count = 1) => {
  if (given.size > largest) {
    showNotice(tooLarge(given.name, given.size), false);
    return;
  }
  let text;
  try {
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(await given.arrayBuffer());
  } catch {
    showNotice(`${given.name} is not UTF-8 text, so it cannot be read. Save it as UTF-8.`, false);
    return;
  }
  const words = [count > 1 ? `Only ${given.name} was taken, one file at a time.` : `This is ${given.name}.`];
  if (text.includes("\r")) words.push("Its Windows line endings are left out here, the program keeps them.");
  replace(text.replace(/\r\n?/g, "\n"), given.name, words.join(" "));
  byId("whole").scrollTo(0, 0);
};

byId("empty").addEventListener("click", async () => {
  const text = await navigator.clipboard?.readText?.().catch(() => "");
  replace(text ?? "", "pasted.yml", text ? "This is what you copied." : "Paste your text into the field now.");
  whole.field.focus();
});

byId("open").addEventListener("click", () => byId("file").click());
byId("file").addEventListener("change", ({ target }) => {
  if (target.files[0]) takeFile(target.files[0]);
  target.value = "";
});

const hasFiles = (event) => event.dataTransfer?.types.includes("Files");
const markDrop = (isOver) => document.body.classList.toggle("dropping", isOver);
addEventListener("dragover", (event) => {
  if (!hasFiles(event)) return;
  event.preventDefault();
  markDrop(true);
});
addEventListener("dragleave", (event) => {
  if (!event.relatedTarget) markDrop(false);
});
addEventListener("drop", (event) => {
  markDrop(false);
  if (!hasFiles(event)) return;
  event.preventDefault();
  const { files } = event.dataTransfer;
  if (files[0]) takeFile(files[0], files.length);
});

// ---- typing, keys and buttons

whole.onchange = (text) => {
  forgetBefore();
  if (text.length > largest) {
    wanted = null;
    showNotice(tooLarge("This text", text.length), false);
    return;
  }
  lookAgain();
};
part.onchange = changePart;

byId("place").addEventListener("change", ({ target }) => {
  file.at = target.value;
  lookAgain();
});

byId("names").addEventListener("keydown", (event) => {
  const last = Math.min(parts.length, mostNames) - 1;
  const next = {
    ArrowRight: chosen === last ? 0 : chosen + 1,
    ArrowDown: chosen === last ? 0 : chosen + 1,
    ArrowLeft: chosen === 0 ? last : chosen - 1,
    ArrowUp: chosen === 0 ? last : chosen - 1,
    Home: 0,
    End: last,
  }[event.key];
  if (next === undefined) return;
  event.preventDefault();
  choose(next);
  byId(`name-${next}`).focus();
});

const copy = async (button, text) => {
  const label = button.firstChild;
  const word = label.data;
  try {
    await navigator.clipboard.writeText(text);
    label.data = "Copied";
    say("Copied.");
  } catch {
    label.data = "Not allowed";
    say("The browser does not allow copying. Select the text and copy it yourself.");
  }
  button.disabled = true;
  setTimeout(() => {
    label.data = word;
    button.disabled = false;
  }, 1200);
};
byId("copy-whole").addEventListener("click", ({ currentTarget }) => copy(currentTarget, whole.text));
for (const button of document.querySelectorAll("[data-copy]")) {
  button.addEventListener("click", () => copy(button, byId(button.dataset.copy).textContent));
}

/** Tells a screen reader something, but not while somebody types. */
let sayTimer;
const say = (text) => {
  clearTimeout(sayTimer);
  sayTimer = setTimeout(() => (byId("status").textContent = text), pause);
};

// ---- the start: everything is loaded now, so that the page needs no connection later

const load = async (address) => {
  const answer = await fetch(new URL(address, import.meta.url));
  if (!answer.ok) throw new Error(`${address}: ${answer.status}`);
  return answer;
};

const start = async () => {
  const library = load("ymlio.wasm").then((answer) => answer.arrayBuffer());
  const texts = Object.keys(examples).map(async (name) => {
    examples[name].text = await (await load(`examples/${name}.yml`)).text();
  });
  const started = startWorker();
  started.onmessage = ({ data: { id, answer, error } }) => {
    const { resolve, reject } = waiting.get(id);
    waiting.delete(id);
    if (error) reject(new Error(error));
    else resolve(answer);
  };
  started.onerror = () => waiting.forEach(({ reject }) => reject(new Error("the worker cannot run")));
  worker = started;
  await Promise.all(texts);
  const buttons = byId("examples").querySelectorAll("button");
  for (const button of buttons) button.addEventListener("click", () => showExample(button));
  if (!whole.text) showExample(buttons[0]);
  const bytes = await library;
  await ask("start", bytes, [bytes]);
  isReady = true;
  work();
};

start().catch((error) => {
  console.error(error);
  showText(byId("parts-message"), "The page could not be loaded completely. Load it again, or try another browser.");
});
