// Makes one request for `try.mjs`, which waits for it: `http` in an extension
// returns the answer itself, not a promise. Reads the request from stdin.
import { readFileSync } from "node:fs";

const { url, method, headers, body, limit, cut, domains, local } = JSON.parse(readFileSync(0, "utf8"));

function check({ protocol, hostname, href }) {
  if (protocol !== "https:" && !(local && protocol === "http:")) {
    throw new Error(`${href} is not an address Iwaks can open`);
  }
  const allowed = domains.some((d) => (d.startsWith("*.") ? hostname.endsWith(d.slice(1)) : hostname === d));
  if (!allowed) throw new Error(`${hostname} is not in the extension's list of domains`);
}

async function send() {
  let next = { url: new URL(url), method, headers };
  for (let hops = 0; hops <= 5; hops++) {
    check(next.url);
    const answer = await fetch(next.url, {
      method: next.method,
      headers: { "user-agent": "Iwaks", ...next.headers },
      body: next.method === "POST" ? body : undefined,
      redirect: "manual",
    });
    const target = [301, 302, 303, 307, 308].includes(answer.status) && answer.headers.get("location");
    if (!target) return { answer, url: next.url.href };
    const to = new URL(target, next.url);
    next = {
      url: to,
      method: answer.status >= 307 ? next.method : "GET",
      // They may hold a token meant for the first host only.
      headers: Object.fromEntries(
        Object.entries(next.headers).filter(([name]) => to.origin === next.url.origin || /^range$/i.test(name)),
      ),
    };
  }
  throw new Error("too many redirects");
}

async function read(answer) {
  const parts = [];
  let size = 0;
  for await (const part of answer.body ?? []) {
    parts.push(part);
    size += part.length;
    if (size > limit) {
      if (cut) break;
      throw new Error("the answer is larger than allowed");
    }
  }
  return Buffer.concat(parts).toString("utf8");
}

let result;
try {
  const { answer, url: final } = await send();
  const text = await read(answer);
  result = { status: answer.status, url: final, headers: Object.fromEntries(answer.headers), body: text };
} catch (e) {
  result = { error: e.cause?.message ?? e.message };
}
process.stdout.write(JSON.stringify(result), () => process.exit());
