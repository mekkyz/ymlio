// A text field with colours. The field itself is a normal one, so keyboards, phones and screen readers know it. Its
// letters are see-through, and the same text stands behind it with colours, only as many lines as the screen shows.

const classes = ["is-key", "is-text", "is-number", "is-word", "is-alias", "is-comment", "is-template"];
const linesAround = 40;

const element = (name, className, text) => {
  const made = document.createElement(name);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
};

/** Where every line starts. */
const startsOf = (text) => {
  const starts = [0];
  for (let at = text.indexOf("\n"); at >= 0; at = text.indexOf("\n", at + 1)) starts.push(at + 1);
  return starts;
};

/** Counts letters that are twice as wide twice, only to find the longest line. */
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

export class Editor {
  #text = "";
  #starts = [0];
  #colours = [];
  #marks = [];
  #changed = new Map();
  #shown = "";

  constructor(box, { label, placeholder, describedBy }) {
    this.box = box;
    this.sheet = element("div", "sheet");
    this.gutter = element("div", "gutter");
    this.paint = element("div", "paint");
    this.sizer = element("div", "sizer");
    this.lines = element("div", "lines");
    this.field = element("textarea");
    this.gutter.ariaHidden = this.paint.ariaHidden = "true";
    this.gutter.append(element("div", "sizer"), element("div", "lines"));
    this.paint.append(this.sizer, this.lines);
    this.sheet.append(this.gutter, this.paint, this.field);
    box.append(this.sheet);
    const { field } = this;
    Object.assign(field, { wrap: "off", spellcheck: false, autocapitalize: "off", autocomplete: "off", placeholder });
    field.setAttribute("autocorrect", "off");
    field.setAttribute("aria-label", label);
    if (describedBy) field.setAttribute("aria-describedby", describedBy);
    field.addEventListener("input", () => {
      this.#take(field.value);
      this.onchange?.(this.#text);
    });
    // the box around it scrolls, never the field itself
    field.addEventListener("scroll", () => field.scrollTo(0, 0));
    box.addEventListener("scroll", () => this.draw(), { passive: true });
    new ResizeObserver(() => this.draw()).observe(box);
  }

  get text() {
    return this.#text;
  }

  /** Replaces the text. The cursor stays where it is in the part that is the same. */
  set text(text) {
    if (text === this.#text) return;
    const { selectionStart, selectionEnd } = this.field;
    const [same, sameEnd] = this.#common(text);
    const move = (at) => (at <= same ? at : Math.max(same, at - this.#text.length + text.length));
    const [start, end] = [selectionStart, selectionEnd].map((at) => (at > this.#text.length - sameEnd ? move(at) : Math.min(at, text.length)));
    this.field.value = text;
    this.field.setSelectionRange(start, end);
    this.#take(this.field.value);
  }

  get lineCount() {
    const { length } = this.#starts;
    return this.#text === "" || this.#text.endsWith("\n") ? length - 1 : length;
  }

  set label(label) {
    this.field.setAttribute("aria-label", label);
  }

  set isBroken(isBroken) {
    if (isBroken) this.field.setAttribute("aria-invalid", "true");
    else this.field.removeAttribute("aria-invalid");
  }

  set isLocked(isLocked) {
    this.field.readOnly = isLocked;
    this.box.classList.toggle("locked", isLocked);
  }

  /** The colours as start, end and class in turn, the marked places, and the changed lines with their pieces. */
  show({ colours = [], marks = [], changed = [] }) {
    this.#colours = colours;
    this.#marks = marks;
    this.#changed = new Map(changed);
    this.draw(true);
  }

  /** Puts the cursor to a place and selects it. */
  select(start, end = start) {
    this.field.focus({ preventScroll: true });
    this.field.setSelectionRange(start, end);
    this.reveal(firstIndex(this.#starts.length, (line) => this.#starts[line] > start));
  }

  /** Scrolls a line into the middle if it is not there yet. The first one is 1. */
  reveal(line) {
    const { box } = this;
    const height = this.#lineHeight();
    const top = (line - 1) * height;
    if (top < box.scrollTop + height || top > box.scrollTop + box.clientHeight - 3 * height) {
      box.scrollTo(0, Math.max(0, top - box.clientHeight / 2));
    }
    this.draw();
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

  /** Takes over a new text. Until somebody says better, the old colours move with it. */
  #take(text) {
    const [start, sameEnd] = this.#common(text);
    const end = this.#text.length - sameEnd;
    const by = text.length - this.#text.length;
    const moved = [];
    for (let i = 0; i < this.#colours.length; i += 3) {
      const [from, to, kind] = this.#colours.slice(i, i + 3);
      const left = from <= start ? from : from >= end ? from + by : start;
      const right = to < start ? to : to >= end ? to + by : start;
      if (left < right) moved.push(left, right, kind);
    }
    this.#colours = moved;
    this.#marks = this.#marks.flatMap((mark) => {
      if (mark.end <= start) return [mark];
      return mark.start >= end ? [{ ...mark, start: mark.start + by, end: mark.end + by }] : [];
    });
    this.#changed = new Map();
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
    this.sizer.textContent = longest;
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
    if (!height) return;
    const top = Math.floor(this.box.scrollTop / height);
    const room = Math.ceil(this.box.clientHeight / height);
    // in steps, so that most scrolling needs no new lines
    const first = Math.max(0, Math.floor(top / linesAround) * linesAround - linesAround);
    const last = Math.min(this.#starts.length, first + room + 3 * linesAround);
    const shown = `${first} ${last}`;
    if (!isNew && shown === this.#shown) return;
    this.#shown = shown;
    const [numbers, lines] = [document.createDocumentFragment(), document.createDocumentFragment()];
    const signs = new Map(this.#marks.map((mark) => [this.#lineOf(mark.start), ` ${mark.kind}`]));
    for (let line = first; line < last; line++) {
      const kind = this.#changed.has(line + 1) ? " changed" : "";
      numbers.append(element("div", `number${kind}${signs.get(line) ?? ""}`, String(line + 1)));
      lines.append(this.#line(line, kind));
    }
    for (const [box, content] of [[this.gutter.lastChild, numbers], [this.lines, lines]]) {
      box.style.setProperty("--first", first);
      box.replaceChildren(content);
    }
  }

  #lineOf(at) {
    return firstIndex(this.#starts.length, (line) => this.#starts[line] > at) - 1;
  }

  #line(line, kind) {
    const start = this.#starts[line];
    const end = (this.#starts[line + 1] ?? this.#text.length + 1) - 1;
    const shown = element("div", `line${kind}`);
    const pieces = [];
    const colours = this.#colours;
    for (let i = 3 * firstIndex(colours.length / 3, (run) => colours[3 * run + 1] > start); i < colours.length && colours[i] < end; i += 3) {
      pieces.push([colours[i], colours[i + 1], classes[colours[i + 2]]]);
    }
    for (const mark of this.#marks) if (mark.start < end && mark.end > start) pieces.push([mark.start, mark.end, mark.kind]);
    for (const [from, to] of this.#changed.get(line + 1) ?? []) pieces.push([from, to, "words"]);
    const cuts = new Set([start, end]);
    for (const [from, to] of pieces) cuts.add(Math.max(from, start)).add(Math.min(to, end));
    const places = [...cuts].sort((one, two) => one - two);
    for (let i = 0; i + 1 < places.length; i++) {
      const [from, to] = [places[i], places[i + 1]];
      const names = pieces.filter((piece) => piece[0] <= from && piece[1] >= to).map((piece) => piece[2]);
      shown.append(names.length ? element("span", names.join(" "), this.#text.slice(from, to)) : this.#text.slice(from, to));
    }
    return shown;
  }
}
