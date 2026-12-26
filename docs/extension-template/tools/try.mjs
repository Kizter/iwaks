// npm run try -- <extension> search <query> [page]
// npm run try -- <extension> browse [kind] [id]
// npm run try -- <extension> resolve <id>
//
// Contacts the real service, and says when an address could not be used in
// Iwaks. Settings come from `settings.local.json`, which git ignores:
// { "my-music": { "server": "https://..." } }
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { load } from "./sandbox.mjs";

const at = (path) => new URL(`../${path}`, import.meta.url);
const [id, action, input, page = "1"] = process.argv.slice(2);
if (!["search", "browse", "resolve"].includes(action) || (!input && action !== "browse")) {
  console.error("usage: npm run try -- <extension> search <query> [page] | browse [kind] [id] | resolve <id>");
  process.exit(1);
}
const manifest = JSON.parse(readFileSync(at(`extensions/${id}/manifest.json`), "utf8"));
const local = at("settings.local.json");
const settings = existsSync(local) ? JSON.parse(readFileSync(local, "utf8"))[id] : {};

function request(wanted, limits = { limit: 10 * 1024 * 1024 }) {
  const { domains, localNetwork = false } = manifest;
  const { stdout, error } = spawnSync(process.execPath, [fileURLToPath(at("tools/request.mjs"))], {
    input: JSON.stringify({ ...wanted, ...limits, domains, local: localNetwork }),
    encoding: "utf8",
    maxBuffer: 100 * 1024 * 1024,
    timeout: 30_000,
  });
  if (error) throw new Error(error.code === "ETIMEDOUT" ? "the request took too long" : error.message);
  const { error: refused, ...answer } = JSON.parse(stdout);
  if (refused) throw new Error(refused);
  return answer;
}

/** Fetch only the start of a file, to see that it is allowed and there. */
function check(what, url, headers = {}) {
  if (!url) return;
  try {
    const wanted = { url, method: "GET", headers: { ...headers, range: "bytes=0-15" }, body: "" };
    const { status, headers: got } = request(wanted, { limit: 16, cut: true });
    const ok = status === 200 || status === 206;
    console.error(`${ok ? "ok    " : "FAILED"} ${what}: ${status} ${got["content-type"] ?? ""}`);
    if (!ok) process.exitCode = 1;
  } catch (e) {
    console.error(`FAILED ${what}: ${e.message}`);
    process.exitCode = 1;
  }
}

try {
  const extension = load(id, request, { settings, log: (...parts) => console.error("log:", ...parts) });
  const start = Date.now();
  const args = {
    search: { query: input, page: Number(page) },
    browse: input ? { kind: input, id: process.argv[5] } : {},
    resolve: { id: input },
  };
  const answer = await extension[action](args[action]);
  const seconds = (Date.now() - start) / 1000;
  console.log(JSON.stringify(answer, null, 2));
  console.error(`took ${seconds.toFixed(1)} s${seconds > 30 ? ", but Iwaks stops after 30 s" : ""}`);

  const lists = { search: "items", browse: "shelves", resolve: "options" };
  let list = answer?.[lists[action]];
  if (!Array.isArray(list)) throw new Error(`the answer needs a list called ${lists[action]}`);
  if (action === "browse") list = list.flatMap((shelf) => shelf.items ?? []);
  const needed = { search: ["id", "title"], browse: ["kind", "id", "title"], resolve: ["id", "label", "url"] }[action];
  const left = list.filter((one) => needed.some((key) => typeof one[key] !== "string" || !one[key]));
  if (left.length > 0) throw new Error(`${left.length} of ${list.length} would be left out: they need ${needed.join(", ")}`);

  if (action !== "resolve") {
    check("first cover", list.find((song) => song.coverUrl)?.coverUrl);
  } else {
    for (const option of list) check(option.label, option.url, option.headers);
    check("cover", answer.coverUrl);
  }
} catch (e) {
  console.error(`FAILED ${e.message}`);
  process.exitCode = 1;
}
