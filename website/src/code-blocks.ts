import {
  type AnnotationRenderOptions,
  definePlugin,
  type ExpressiveCodeBlock,
  ExpressiveCodeAnnotation,
  InlineStyleAnnotation,
  type StarlightExpressiveCodeOptions,
} from "@astrojs/starlight/expressive-code";
import { h, select } from "@astrojs/starlight/expressive-code/hast";
import { dark, light } from "./code-theme.ts";
import { wholeWords } from "./flags.ts";

const isCommand = (line: string) => line.startsWith("$ ");
const sessions = new WeakSet<ExpressiveCodeBlock>();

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
      codeBlock.props.hangingIndent = 2;
      let isInChange = false;
      const added: number[] = [];
      const removed: number[] = [];
      codeBlock.getLines().forEach(({ text }, index) => {
        if (text.startsWith("@@")) isInChange = true;
        else if (/^[^ +-]/.test(text)) isInChange = false;
        else if (isInChange && text.startsWith("+")) added.push(index + 1);
        else if (isInChange && text.startsWith("-")) removed.push(index + 1);
      });
      codeBlock.props.ins = added;
      codeBlock.props.del = removed;
    },
    annotateCode: ({ codeBlock }) => {
      if (!sessions.has(codeBlock)) return;
      for (const line of codeBlock.getLines().filter(({ text }) => isCommand(text))) {
        const color = (foreground: "faint" | "key", columnStart: number, columnEnd: number) =>
          [dark, light].forEach((theme, styleVariantIndex) =>
            line.addAnnotation(new InlineStyleAnnotation({ inlineRange: { columnStart, columnEnd }, color: theme.palette[foreground], styleVariantIndex })),
          );
        color("faint", 0, 1);
        color("key", 2, line.text.length);
      }
    },
    postprocessRenderedBlock: ({ codeBlock, renderData }) => {
      // the search looks at the text first
      renderData.blockAst.properties["data-pagefind-weight"] = "0.2";
      const button = select("[data-code]", renderData.blockAst);
      if (sessions.has(codeBlock)) {
        const commands = codeBlock.code.split("\n").filter(isCommand);
        // the button wants this character instead of a line break
        button!.properties.dataCode = commands.map((line) => line.slice(2)).join("\u007f");
      } else if (codeBlock.language === "text") {
        const frame = select("figure", renderData.blockAst)!;
        const copy = select(".copy", frame);
        frame.children = frame.children.filter((child) => child !== copy);
      }
    },
  },
});

class Whole extends ExpressiveCodeAnnotation {
  // one element around all parts, because a line can break between two
  override render = ({ nodesToTransform: [...parts] }: AnnotationRenderOptions) => parts.map((_, place) => (place ? h(null) : h("span.whole", parts)));
}
const wholeInCode = definePlugin({
  name: "whole-words",
  hooks: {
    annotateCode: ({ codeBlock }) => {
      for (const line of codeBlock.getLines()) {
        for (const { index, 0: word } of line.text.matchAll(wholeWords())) {
          line.addAnnotation(new Whole({ inlineRange: { columnStart: index, columnEnd: index + word.length }, renderPhase: "latest" }));
        }
      }
    },
  },
});

export default {
  themes: [dark, light],
  plugins: [session, wholeInCode],
  frames: { extractFileNameFromCode: false },
  minSyntaxHighlightingColorContrast: 4.5,
  defaultProps: { wrap: true, overridesByLang: { "sh,text,powershell": { frame: "none", preserveIndent: false }, yaml: { hangingIndent: 2 } } },
  styleOverrides: {
    borderRadius: "0.25rem",
    borderColor: "var(--line)",
    codeFontFamily: "var(--__sl-font-mono)",
    codeFontSize: "0.875rem",
    codeLineHeight: "1.5",
    codePaddingInline: "0.75rem",
    codePaddingBlock: "0.625rem",
    uiFontFamily: "var(--__sl-font-mono)",
    uiFontSize: "0.8125rem",
    uiPaddingInline: "0.75rem",
    uiPaddingBlock: "0.375rem",
    frames: {
      frameBoxShadowCssValue: "none",
      editorTabBarBackground: "transparent",
      editorTabBarBorderBottomColor: "var(--line)",
      editorActiveTabBackground: "transparent",
      editorActiveTabForeground: "var(--sl-color-gray-3)",
      editorActiveTabIndicatorTopColor: "transparent",
      editorActiveTabIndicatorBottomColor: "transparent",
      inlineButtonBorderOpacity: "0",
    },
    // the first colour is for the dark theme
    textMarkers: {
      insBackground: ["#2a362e", "#e0ebe3"],
      delBackground: ["#3a2f30", "#f3e0e3"],
      insDiffIndicatorContent: "''",
      delDiffIndicatorContent: "''",
      lineMarkerAccentWidth: "0",
    },
  },
} satisfies StarlightExpressiveCodeOptions;
