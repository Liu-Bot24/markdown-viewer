// Tauri 2 transport for shells/win (relies on app.withGlobalTauri = true).
export function createTauriTransport() {
  function api() {
    const t = globalThis.__TAURI__;
    if (!t || !t.core || !t.event) {
      throw new Error('Tauri global API (__TAURI__) is not available');
    }
    return t;
  }

  return {
    invoke(ch, args) {
      const safeArgs = JSON.parse(JSON.stringify(args ?? []));
      return api().core.invoke('mdv', { ch, args: safeArgs });
    },
    onEvent(emit) {
      api().event.listen('mdv', (ev) => {
        const p = ev && ev.payload;
        if (p && typeof p.ch === 'string') emit(p.ch, p.payload);
      });
    },
  };
}
