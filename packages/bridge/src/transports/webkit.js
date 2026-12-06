// WKWebView messageHandler transport for shells/mac.
export function createWebKitTransport() {
  return {
    invoke(ch, args) {
      const safeArgs = JSON.parse(JSON.stringify(args ?? []));
      return window.webkit.messageHandlers.mdv.postMessage({ ch, args: safeArgs });
    },
    // Native Swift calls window.__mdvEmit(ch, payload) directly via evaluateJavaScript.
    onEvent() {},
  };
}
