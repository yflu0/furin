// Executed in an isolated world in the selected top-level document.
async function readPage(request, expectedOrigin) {
  if (location.origin !== expectedOrigin) return {error: "target_lost"};
  if (/\/(?:login|signin|sign-in)(?:\/|$)/i.test(location.pathname)) return {error: "auth_expired"};
  const arg = request.argument;
  switch (request.op) {
    case "selector": {
      const node = document.querySelector(arg);
      const text = node instanceof HTMLElement ? node.innerText : node?.textContent;
      return {exists: !!node, text: (text || "").slice(0, 65536)};
    }
    case "eval": {
      const properties = {"document.title": document.title, "document.readyState": document.readyState,
                          "document.visibilityState": document.visibilityState, "location.pathname": location.pathname};
      return Object.hasOwn(properties, arg) ? {exists: true, text: properties[arg]} : {error: "invalid_expression"};
    }
    case "fetch": {
      const url = new URL(arg, location.href);
      if (url.origin !== expectedOrigin || !/^https?:$/.test(url.protocol) || url.username || url.password)
        return {error: "invalid_url"};
      const response = await fetch(url, {method: "GET", mode: "same-origin", redirect: "manual",
                                         credentials: "same-origin", cache: "no-store", signal: AbortSignal.timeout(10000)});
      if ([401, 302].includes(response.status) || response.type === "opaqueredirect") return {error: "auth_expired"};
      const reader = response.body?.getReader();
      if (!reader) return {error: "empty_body"};
      const chunks = [];
      let length = 0;
      for (;;) {
        const {value, done} = await reader.read();
        if (done) break;
        length += value.length;
        if (length > 262144) { await reader.cancel(); return {error: "response_too_large"}; }
        chunks.push(value);
      }
      const bytes = new Uint8Array(length);
      let offset = 0;
      for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.length; }
      return {exists: true, status: response.status, json: JSON.parse(new TextDecoder().decode(bytes))};
    }
    default: return {error: "invalid_operation"};
  }
}
