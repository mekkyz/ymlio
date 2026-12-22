import { definePlugin, InlineStyleAnnotation } from "@astrojs/starlight/expressive-code";
import { select } from "@astrojs/starlight/expressive-code/hast";
import { dark, light } from "./src/code-theme.js";

const isCommand = (line) => line.startsWith("$ ");
const sessions = new WeakSet();

/** Blocks with commands and their output, which are `console` in the Markdown. */
const session = definePlugin({
  name: "session",
  hooks: {
    preprocessLanguage: ({ codeBlock }) => {
      if (codeBlock.language !== "console") return;
      sessions.add(codeBlock);
      // the highlighter for console takes every # for a prompt
      codeBlock.language = "text";
      codeBlock.props.preserveIndent = true;
      let isInChange = false;
      const changed = { "+": [], "-": [] };
      codeBlock.getLines().forEach(({ text }, index) => {
        if (text.startsWith("@@")) isInChange = true;
        else if (/^[^ +-]/.test(text)) isInChange = false;
        else if (isInChange) changed[text[0]]?.push(index + 1);
      });
      codeBlock.props.ins = changed["+"];
      codeBlock.props.del = changed["-"];
    },
    annotateCode: ({ codeBlock }) => {
      if (!sessions.has(codeBlock)) return;
      for (const line of codeBlock.getLines().filter(({ text }) => isCommand(text))) {
        const color = (foreground, columnStart, columnEnd) =>
          [dark, light].forEach((theme, styleVariantIndex) =>
            line.addAnnotation(new InlineStyleAnnotation({ inlineRange: { columnStart, columnEnd }, color: theme.palette[foreground], styleVariantIndex })),
          );
        color("faint", 0, 1);
        color("key", 2, line.text.length);
      }
    },
    postprocessRenderedBlock: ({ codeBlock, renderData }) => {
      const button = select("[data-code]", renderData.blockAst);
      if (sessions.has(codeBlock)) {
        const commands = codeBlock.code.split("\n").filter(isCommand);
        // the button wants this character instead of a line break
        button.properties.dataCode = commands.map((line) => line.slice(2)).join("\u007f");
      } else if (codeBlock.language === "text") {
        const frame = select("figure", renderData.blockAst);
        frame.children = frame.children.filter((child) => !child.properties?.className?.includes("copy"));
      }
    },
  },
});

export default {
  themes: [dark, light],
  plugins: [session],
  frames: { extractFileNameFromCode: false },
  minSyntaxHighlightingColorContrast: 4.5,
  defaultProps: { wrap: true, overridesByLang: { "sh,text": { frame: "none", preserveIndent: false } } },
  styleOverrides: {
    borderRadius: "0.25rem",
    borderColor: "var(--sl-color-gray-5)",
    codeFontFamily: "var(--__sl-font-mono)",
    codeFontSize: "0.875rem",
    codeLineHeight: "1.5",
    codePaddingInline: "0.75rem",
    codePaddingBlock: "0.625rem",
    uiFontFamily: "var(--__sl-font-mono)",
    frames: { frameBoxShadowCssValue: "none", editorActiveTabIndicatorTopColor: "transparent" },
    // the first colour is for the dark theme
    textMarkers: {
      insBackground: ["#2a362e", "#e0ebe3"],
      delBackground: ["#3a2f30", "#f3e0e3"],
      insDiffIndicatorContent: "''",
      delDiffIndicatorContent: "''",
      lineMarkerAccentWidth: "0",
    },
  },
};
