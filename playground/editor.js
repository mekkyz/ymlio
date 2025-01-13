// A text field with transparent letters, and the coloured text behind it.

const classes = ["is-key", "is-text", "is-number", "is-word", "is-alias", "is-comment", "is-template"];
const linesAround = 40;
/** Limits for one line. The time for its pieces grows with the square of them. */
const mostPieces = 500;
const mostNotes = 20;

export const create = (name, properties = {}, ...content) => {
  const made = Object.assign(document.createElement(name), properties);
  made.append(...content);
  return made;
};
const div = (className, ...content) => create("div", { className }, ...content);

const startsOf = (text) => {
  const starts = [0];
  for (let at = text.indexOf("\n"); at >= 0; at = text.indexOf("\n", at + 1)) starts.push(at + 1);
  return starts;
};

/** Counts wide letters twice, to find the longest line. */
const widthOf = (line) => line.length + (line.match(/[\u1100-\uffdc\t]/g)?.length ?? 0);

/** The index of the first item for which a test is true. */
const firstIndex = (length, test) => {
  let [low, high] = [0, length];
  while (low < high) {
    const middle = (low + high) >> 1;
    if (test(middle)) high = middle;
    else low = middle + 1;
  }
  return low;
};

/** The right end of the text in a line. */
const endOf = (line) => {
  const range = document.createRange();
  range.selectNodeContents(line);
  return range.getBoundingClientRect().right;
};

export const isIn = (lines, line) => Boolean(lines) && line >= lines[0] && line <= lines[1];

export class Editor {
  #text = "";
  /** Where every line starts. */
  #starts = [0];
  /** Pieces of the text in order, each with start, end and class. */
  #layers = [[], [], [], []];
  /** The words that were there before, by the start of a changed line. */
  #changed = new Map();
  /** By the number of the line. Each note is the name of an element and its text. */
  #notes = new Map();
  #names = new Map();
  #gone = new Set();
  #open = null;
  #over = null;
  #under = 0;
  #drawn = "";
  #first = 0;
  #wanted = 1;
  /** Where the last page key put the cursor, and the column that it had at first. */
  #paged = {};

  constructor(box, placeholder = "") {
    this.box = box;
    this.numbers = div("lines");
    this.longest = div("sizer");
    this.lines = div("lines");
    this.names = div("lines");
    this.note = div("note");
    this.note.hidden = true;
    this.field = create("textarea", { wrap: "off", spellcheck: false, autocapitalize: "off", autocomplete: "off", placeholder });
    this.field.setAttribute("autocorrect", "off");
    this.gutter = div("gutter", div("sizer"), this.numbers);
    const behind = [this.gutter, div("paint", this.longest, this.lines), div("names", this.names)];
    for (const one of behind) one.ariaHidden = "true";
    this.sheet = div("sheet", ...behind, this.field, this.note);
    box.append(this.sheet);
    this.#listen();
  }

  #listen() {
    const { box, field } = this;
    let selected = [0, 0], isTouch = false, height = 0;
    field.addEventListener("beforeinput", (event) => {
      selected = [field.selectionStart, field.selectionEnd];
      if (!event.inputType.startsWith("history")) return;
      event.preventDefault();
      this.onstep?.(event.inputType === "historyUndo");
    });
    field.addEventListener("input", ({ inputType }) => this.#change(field.value, inputType, selected));
    field.addEventListener("pointermove", (event) => event.pointerType === "mouse" && !event.buttons && this.#hover(this.#lineUnder(event)));
    field.addEventListener("pointerleave", () => this.#hover(0));
    field.addEventListener("pointerdown", ({ pointerType }) => (isTouch = pointerType === "touch"));
    // a finger that opens another part does not need the keyboard
    field.addEventListener("mousedown", (event) => {
      const line = this.#lineUnder(event);
      if (isTouch && this.linesAt?.(line) && !isIn(this.#open, line)) event.preventDefault();
    });
    field.addEventListener("click", (event) => {
      if (field.selectionStart === field.selectionEnd || isTouch) this.place(this.#lineUnder(event));
    });
    field.addEventListener("keydown", (event) => {
      const { key, shiftKey, ctrlKey, metaKey } = event;
      if (event.altKey || event.isComposing) return;
      if (/^Page(Up|Down)$/.test(key) && !ctrlKey && !metaKey) {
        event.preventDefault();
        this.#turnPage(key === "PageDown", shiftKey);
      }
      // Firefox moves only the cursor
      if (ctrlKey ? /^(Home|End)$/.test(key) : metaKey && /^Arrow(Up|Down)$/.test(key)) setTimeout(() => this.#follow());
    });
    field.addEventListener("keyup", ({ key }) => {
      if (/^(Arrow|Page|Home|End)/.test(key)) this.place(this.#lineOf(this.#cursor));
      if (key === "Escape") this.explain(0);
    });
    field.addEventListener("blur", () => this.explain(0));
    // the box around it scrolls, never the field itself
    field.addEventListener("scroll", () => field.scrollTo(0, 0));
    box.addEventListener("scroll", () => this.draw(), { passive: true });
    new ResizeObserver(() => {
      const top = (this.#wanted - 1) * this.#lineHeight();
      const wasThere = top >= box.scrollTop && top < box.scrollTop + height;
      height = box.clientHeight;
      if (wasThere) this.reveal(this.#wanted);
      this.draw(true);
    }).observe(box);
  }

  get text() {
    return this.#text;
  }

  /** Replaces only what is different, so that the cursor stays where it is. */
  set text(text) {
    if (text === this.#text) return;
    const [start, end] = this.#common(text);
    if (this.field.value !== text) this.field.setRangeText(text.slice(start, text.length - end), start, this.#text.length - end, "preserve");
    this.#take(text, start, end);
  }

  /** Somebody has changed the text. */
  #change(text, kind, selected) {
    if (text === this.#text) return;
    const isAll = selected[0] === 0 && selected[1] === this.#text.length;
    this.onbefore?.(kind, selected);
    this.text = text;
    this.#wanted = this.line;
    this.onchange?.(text, isAll && kind);
  }

  /** Changes the text like somebody who types, and puts the cursor behind the change. */
  replace(text) {
    const { selectionStart, selectionEnd } = this.field;
    const end = text.length - this.#common(text)[1];
    this.#change(text, "repair", [selectionStart, selectionEnd]);
    this.select(end);
  }

  get lineCount() {
    const { length } = this.#starts;
    return this.#text === "" || this.#text.endsWith("\n") ? length - 1 : length;
  }

  /** The line of the cursor, the first one is 1. */
  get line() {
    return this.#lineOf(this.field.selectionStart);
  }

  #lineOf(place) {
    return firstIndex(this.#starts.length, (line) => this.#starts[line] > place);
  }

  /** The end of the selection that the keys move. */
  get #cursor() {
    const { selectionStart, selectionEnd, selectionDirection } = this.field;
    return selectionDirection === "backward" ? selectionStart : selectionEnd;
  }

  /** The start of a line without its spaces. */
  startOf(line) {
    const start = this.#starts[Math.min(line, this.#starts.length) - 1];
    return start + this.#text.slice(start).search(/\S|$/);
  }

  set label(label) {
    this.field.setAttribute("aria-label", label);
  }

  get isBroken() {
    return this.field.ariaInvalid === "true";
  }

  set isBroken(isBroken) {
    this.field.ariaInvalid = isBroken ? "true" : null;
  }

  /** The first and the last line of the part that is open beside this text, or `null`. */
  set open(lines) {
    this.#open = lines;
    this.draw(true);
  }

  /** `colours` has start, end and class in turn. A mark has a place and a message, a note only a line. */
  show({ colours = [], traps = [], mistake, notes = [], names = [], change }) {
    const { new: changed, old } = change ?? { new: [], old: [] };
    const words = changed.flatMap(([, pieces]) => pieces.map((piece) => [...piece, "words"]));
    this.#layers = [
      Array.from({ length: colours.length / 3 }, (_, i) => [colours[3 * i], colours[3 * i + 1], classes[colours[3 * i + 2]]]),
      traps.map(({ start, end }) => [start, end, "trap"]).sort(([one], [two]) => one - two),
      words,
      mistake ? [[mistake.start, mistake.end, "mistake"]] : [],
    ];
    this.#changed = new Map(changed.map(([line, , was]) => [this.#starts[line - 1], was]));
    this.#names = new Map(names);
    this.#notes = new Map();
    this.#gone = new Set();
    const add = (line, ...note) => {
      const all = this.#notes.get(line) ?? [];
      if (all.length < mostNotes) all.push(note);
      this.#notes.set(line, all);
    };
    for (const { line, message } of [...traps, ...notes]) add(line, "p", message);
    const changedLines = new Set(changed.map(([line]) => line));
    for (const [after, texts, more] of old) {
      const line = Math.min(after, this.lineCount);
      if (!changedLines.has(line)) this.#gone.add(line);
      const indent = Math.min(...texts.map((text) => text.search(/\S|$/)));
      for (const text of texts) add(line, "del", text.slice(indent));
      if (more) add(line, "p", `and ${more} more`);
    }
    this.draw(true);
  }

  markMistake({ start, end }) {
    this.#layers[3] = [[start, end, "mistake"]];
    this.draw(true);
  }

  /** Shows what there is to say about a line. */
  explain(line) {
    const { note, box } = this;
    const content = this.#notes.get(line);
    note.hidden = !content;
    if (!content) return "";
    note.replaceChildren(...content.map(([name, text]) => create(name, {}, text)));
    const top = this.#putBeside(line) ?? this.#putBetween(line, content.some(([name]) => name === "del"));
    note.style.top = `${top}px`;
    box.scrollTop = Math.min(Math.max(box.scrollTop, top + note.offsetHeight - box.clientHeight), top);
    return note.textContent;
  }

  /** Beside the lines that it needs, `undefined` where there is no room. */
  #putBeside(line) {
    const { note, box } = this;
    const height = this.#lineHeight();
    const { left, right } = box.getBoundingClientRect();
    const at = line - 1 - this.#first;
    note.classList.remove("between");
    for (let count = 1; ; count++) {
      const near = ({ children }) => [...children].slice(at, at + count);
      const start = 24 + Math.max(...near(this.lines).map(endOf));
      const room = Math.min(right, ...near(this.names).map((one) => (one.firstChild ?? one).getBoundingClientRect().left)) - start - 8;
      if (room < 260) return undefined;
      Object.assign(note.style, { left: `${box.scrollLeft + start - left}px`, width: "", maxWidth: `${Math.min(room, 480)}px` });
      if (note.offsetHeight <= count * height) return (line - 1) * height;
    }
  }

  /** Old lines stand above the line that has taken their place, everything else below its line. */
  #putBetween(line, isOld) {
    const { note, box } = this;
    const height = this.#lineHeight();
    note.classList.add("between");
    const start = this.field.offsetLeft;
    Object.assign(note.style, { left: `${box.scrollLeft + start}px`, width: `${box.clientWidth - start}px`, maxWidth: "" });
    const above = (line - 1) * height - note.offsetHeight;
    return isOld && above >= 0 ? above : line * height;
  }

  /** The cursor or a finger is on a line. */
  place(line = this.line) {
    this.#wanted = line;
    this.onplace?.(line, this.explain(line));
  }

  /** Puts the cursor to a place, but leaves the keyboard of a phone closed. */
  select(start, end = start) {
    if (!matchMedia("(pointer: coarse)").matches) this.field.focus({ preventScroll: true });
    this.field.setSelectionRange(start, end);
    this.reveal(this.line);
    this.place();
  }

  /** Scrolls a line into the middle if it is not there yet, and to the start of a mistake in it. */
  reveal(line) {
    const { box } = this;
    const height = this.#lineHeight();
    const top = (line - 1) * height;
    this.#wanted = line;
    if (top < box.scrollTop + height || top > box.scrollTop + box.clientHeight - 2 * height) {
      box.scrollTo(0, Math.max(0, top - box.clientHeight / 2 + height));
    }
    this.draw();
    const mistake = this.lines.children[line - 1 - this.#first]?.querySelector(".mistake");
    if (!mistake) return;
    const { left, width } = mistake.getBoundingClientRect();
    box.scrollLeft += left + Math.min(width, 160) - box.getBoundingClientRect().right;
  }

  /** Moves the cursor and the text by one screen, and one line stays. */
  #turnPage(isDown, isSelecting) {
    const { box, field } = this;
    const { selectionStart, selectionEnd } = field;
    const cursor = this.#cursor;
    const height = this.#lineHeight();
    const by = Math.max(1, Math.floor(box.clientHeight / height) - 1) * (isDown ? 1 : -1);
    const from = this.#lineOf(cursor);
    const line = Math.min(Math.max(from + by, 1), this.#starts.length);
    const start = this.#starts[line - 1];
    const end = (this.#starts[line] ?? this.#text.length + 1) - 1;
    // a short line on the way does not change the column
    const column = this.#paged.to === cursor ? this.#paged.column : cursor - this.#starts[from - 1];
    const before = this.#text.slice(start, Math.min(start + column, end));
    // not into the middle of an emoji
    const to = start + before.replace(/[\ud800-\udbff]$/, "").length;
    this.#paged = { to, column };
    const other = !isSelecting ? to : cursor === selectionStart ? selectionEnd : selectionStart;
    field.setSelectionRange(Math.min(to, other), Math.max(to, other), to < other ? "backward" : "forward");
    box.scrollTop += by * height;
    this.#follow();
  }

  /** Scrolls only as far as the cursor needs it, with one line around it. */
  #follow() {
    const { box } = this;
    const height = this.#lineHeight();
    const line = this.#lineOf(this.#cursor);
    const top = (line - 1) * height;
    box.scrollTop = Math.min(Math.max(box.scrollTop, top + 2 * height - box.clientHeight), top - height);
    const before = div("line", `${this.#text.slice(this.#starts[line - 1], this.#cursor)}|`);
    this.lines.append(before);
    const left = endOf(before) - this.sheet.getBoundingClientRect().left;
    before.remove();
    box.scrollLeft = Math.min(Math.max(box.scrollLeft, left + 24 - box.clientWidth), left - this.gutter.offsetWidth - 24);
  }

  /** The last line if the mouse is below the text. */
  #lineUnder({ clientY }) {
    const line = Math.floor((clientY - this.sheet.getBoundingClientRect().top) / this.#lineHeight()) + 1;
    return Math.min(Math.max(line, 1), this.lineCount);
  }

  #hover(line) {
    const over = this.linesAt?.(line) ?? null;
    if (over !== this.#over) {
      this.#over = over;
      this.draw(true);
    }
    if (line === this.#under) return;
    this.#under = line;
    const { scrollTop } = this.box;
    this.explain(line || (this.field === document.activeElement ? this.#lineOf(this.#cursor) : 0));
    if (!line) this.box.scrollTop = scrollTop;
  }

  /** How many letters two texts have in common at the start and at the end. */
  #common(text) {
    const old = this.#text;
    const most = Math.min(old.length, text.length);
    let start = 0;
    while (start < most && old.charCodeAt(start) === text.charCodeAt(start)) start++;
    let end = 0;
    while (end < most - start && old.charCodeAt(old.length - 1 - end) === text.charCodeAt(text.length - 1 - end)) end++;
    return [start, end];
  }

  /** Until the new colours are there, the old ones move with the text. */
  #take(text, start, sameEnd) {
    const end = this.#text.length - sameEnd;
    const by = text.length - this.#text.length;
    const move = (pieces) =>
      pieces
        .map(([from, to, name]) => [from <= start ? from : from >= end ? from + by : start, to < start ? to : to >= end ? to + by : start, name])
        .filter(([from, to]) => from < to);
    this.#layers = this.#layers.map(move);
    this.#changed = new Map(move([...this.#changed].map(([at, was]) => [at, at + 1, was])).map(([at, , was]) => [at, was]));
    this.#notes = new Map();
    this.#gone = new Set();
    this.explain(0);
    this.#text = text;
    this.#starts = startsOf(text);
    this.#measure();
    this.draw(true);
  }

  #measure() {
    let [longest, most] = ["", -1];
    for (const line of this.#text.split("\n")) {
      if (line.length * 2 <= most) continue;
      const width = widthOf(line);
      if (width > most) [longest, most] = [line, width];
    }
    this.longest.textContent = longest;
    this.gutter.firstChild.textContent = String(Math.max(10, this.#starts.length));
    this.sheet.style.setProperty("--count", this.#starts.length);
    this.field.scrollTo(0, 0);
  }

  #lineHeight() {
    return Number.parseFloat(getComputedStyle(this.field).lineHeight);
  }

  /** Draws the lines on the screen and some around them. */
  draw(isNew = false) {
    const height = this.#lineHeight();
    // in steps, so that most scrolling needs no new lines
    const first = Math.max(0, Math.floor(this.box.scrollTop / height / linesAround) - 1) * linesAround;
    const last = Math.min(this.#starts.length, first + Math.ceil(this.box.clientHeight / height) + 3 * linesAround);
    if (!isNew && this.#drawn === `${first} ${last}`) return;
    this.#drawn = `${first} ${last}`;
    this.#first = first;
    const [numbers, lines, names] = [[], [], []];
    for (let line = first + 1; line <= last; line++) {
      const kind = this.#kindOf(line);
      const name = this.#names.get(line);
      numbers.push(div(`number${kind}`, line));
      lines.push(this.#line(line, kind));
      names.push(div(`name${kind}`, ...(name ? [create("span", {}, name)] : [])));
    }
    this.sheet.style.setProperty("--first", first);
    this.sheet.style.setProperty("--ratio", devicePixelRatio);
    this.numbers.replaceChildren(...numbers);
    this.lines.replaceChildren(...lines);
    this.names.replaceChildren(...names);
    // a name must not cover the text
    names.forEach(({ firstChild: name }, i) => {
      if (name && endOf(lines[i]) + this.box.scrollLeft > name.getBoundingClientRect().left) name.style.visibility = "hidden";
    });
  }

  #kindOf(line) {
    let kind = "";
    if (isIn(this.#open, line)) {
      kind = " open";
      if (line === this.#open[0]) kind += " first";
      if (line === this.#open[1]) kind += " last";
    } else if (isIn(this.#over, line)) kind = " over";
    if (this.#changed.has(this.#starts[line - 1])) kind += " changed";
    if (this.#gone.has(line)) kind += " gone";
    return kind;
  }

  #line(line, kind) {
    const start = this.#starts[line - 1];
    const end = (this.#starts[line] ?? this.#text.length + 1) - 1;
    const pieces = this.#layers.flatMap((layer) => {
      const first = firstIndex(layer.length, (piece) => layer[piece][1] > start);
      let last = first;
      while (layer[last]?.[0] < end) last++;
      return last - first > mostPieces ? [] : layer.slice(first, last);
    });
    const cuts = new Set([start, end, ...pieces.flatMap(([from, to]) => [Math.max(from, start), Math.min(to, end)])]);
    const places = [...cuts].sort((one, two) => one - two);
    const shown = div(`line${kind}`);
    for (let i = 1; i < places.length; i++) {
      const [from, to] = [places[i - 1], places[i]];
      const names = pieces.filter((piece) => piece[0] <= from && piece[1] >= to).map((piece) => piece[2]);
      const text = this.#text.slice(from, to);
      shown.append(names.length ? create("span", { className: names.join(" ") }, text) : text);
    }
    const was = this.#changed.get(start);
    if (was) shown.append(create("del", {}, was));
    return shown;
  }
}
