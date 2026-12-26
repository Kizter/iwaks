import { readFileSync } from "node:fs";
import vm from "node:vm";

/**
 * Loads an extension much as Iwaks does: plain JavaScript plus `http`,
 * `settings`, `storage` and `log`, and nothing from Node or a browser.
 *
 * `answer({ url, method, headers, body })` stands for the internet and returns
 * `{ status, body }`, perhaps with `url` and `headers`.
 */
export function load(id, answer, { settings = {}, log = () => {} } = {}) {
  const store = new Map();
  const context = vm.createContext({
    settings: Object.freeze({ ...settings }),
    http: (url, { method = "GET", headers = {}, body = "" } = {}) => ({
      url: String(url),
      headers: {},
      ...answer({ url: String(url), method: method.toUpperCase(), headers, body: String(body) }),
    }),
    storage: Object.freeze({
      get: (key) => store.get(String(key)) ?? null,
      set: (key, value) => void store.set(String(key), String(value)),
      remove: (key) => void store.delete(String(key)),
    }),
    log,
    atob,
    btoa,
  });
  // Node has these, Iwaks does not.
  for (const name of ["Intl", "WebAssembly", "console"]) vm.runInContext(`delete globalThis.${name}`, context);
  const file = new URL(`../extensions/${id}/index.js`, import.meta.url);
  vm.runInContext(`"use strict";${readFileSync(file, "utf8")}`, context, { filename: `${id}/index.js` });

  const call = (name) => async (args) => {
    const target = vm.runInContext(`typeof ${name} == "function" ? ${name} : null`, context);
    if (!target) throw new Error(`The extension has no ${name} function.`);
    // Answers leave Iwaks' sandbox as JSON too.
    return JSON.parse(JSON.stringify((await target(args)) ?? null));
  };
  return { search: call("search"), browse: call("browse"), resolve: call("resolve") };
}
