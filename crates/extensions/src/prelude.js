// Runs before an extension's own code and builds the functions it can use.
// Nothing here is a security boundary: every limit is enforced in Rust.
(function (native, settings) {
  const { parse, stringify } = JSON;
  const text = String;

  globalThis.settings = Object.freeze(parse(settings));
  globalThis.log = (...parts) => native.log(parts.map(text).join(" "));
  globalThis.storage = Object.freeze({
    get: (key) => native.get(text(key)) ?? null,
    set: (key, value) => native.set(text(key), text(value)),
    remove: (key) => native.remove(text(key)),
  });
  globalThis.http = (url, { method = "GET", headers = {}, body = "" } = {}) => {
    const request = {
      url: text(url),
      method: text(method).toUpperCase(),
      headers: Object.entries(headers).map(([name, value]) => [name, text(value)]),
      body: text(body),
    };
    const [meta, answer] = native.http(stringify(request));
    return { ...parse(meta), body: answer };
  };

  // Calls the extension and reports exactly one outcome.
  return (target, args) => {
    (async () => stringify(await target(parse(args))) ?? "null")().then(native.done, (error) => {
      let message = "unknown error";
      try {
        message = text(error?.message ?? error);
      } catch {}
      native.fail(message);
    });
  };
})
