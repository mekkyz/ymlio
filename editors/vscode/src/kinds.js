// What is a surprise in one file is normal in a file of another kind.

/** Ansible reads yes and no as true and false, and most people write them there. */
const isAnsible = ({ languageId, uri: { path } }, text) => {
  if (languageId === "ansible" || /\/(group_vars|host_vars|roles\/[^/]+\/(defaults|handlers|meta|tasks|vars))\//.test(path)) return true;
  const has = (keys) => new RegExp(`^(- |  )(${keys}):`, "m").test(text);
  const isPlaybook = has("hosts") && has("roles|tasks|pre_tasks|post_tasks|handlers");
  return /^- /m.test(text) && (isPlaybook || /\/(tasks|handlers)\//.test(path));
};

/** GitHub reads the key `on` as a text, also before the first job is written. */
const isWorkflow = ({ languageId, uri: { path } }, text) => {
  if (languageId === "github-actions-workflow" || /\/\.github\/workflows\/[^/]+$/.test(path)) return true;
  const usual = ["name", "run-name", "on", "permissions", "env", "defaults", "concurrency", "jobs"];
  return [...text.matchAll(/^([\w-]+):/gm)].every(([, key]) => usual.includes(key));
};

/** A program fills in the values first, and quotes would make a text of a number. */
const isTemplate = (document, text) =>
  /template[^/]*$/i.test(document.uri.path) || (/^[^"'#\n]*[\w./:-]\{\{/m.test(text) && !isAnsible(document, text));

/** The findings without those that are normal in such a file. */
export const surprising = (findings, document, text) => {
  const isIn = (isKind, rule) => findings.some((finding) => finding.rule === rule) && isKind(document, text);
  const inAnsible = isIn(isAnsible, "boolean-word");
  const inWorkflow = isIn(isWorkflow, "boolean-word");
  const inTemplate = isIn(isTemplate, "template-braces");
  const isKeyOn = (start) => /^\n?on\b/.test(text.slice(Math.max(0, start - 1), start + 3));
  const isNormal = ({ rule, start }) => {
    if (rule === "template-braces") return inTemplate;
    return rule === "boolean-word" && (inAnsible || (inWorkflow && isKeyOn(start)));
  };
  return findings.filter((finding) => !isNormal(finding));
};
