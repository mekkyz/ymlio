// Runs in the extension host: every test of the file that WHICH names.
const { appendFileSync } = require("node:fs");

exports.run = async () => {
  const say = (line) => appendFileSync(process.env.RESULTS, `${line}\n`);
  let failed = 0;
  for (const name of process.env.WHICH.split(" ")) {
    for (const [title, test] of Object.entries(require(`./${name}.js`))) {
      const start = Date.now();
      try {
        const remark = await test();
        say(`ok      ${title}, ${Date.now() - start} ms${remark ? `\n        ${remark}` : ""}`);
      } catch (error) {
        failed += 1;
        say(`FAILED  ${title}\n${error.stack}`);
      }
    }
  }
  say(failed ? `${failed} failed` : "all passed");
};
