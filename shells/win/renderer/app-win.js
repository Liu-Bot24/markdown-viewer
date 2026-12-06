// Windows Tauri 2 desktop entry: install the shared bridge over Tauri, then start the app.
import { createBridge } from '../../../packages/bridge/src/bridge.js';
import { createTauriTransport } from '../../../packages/bridge/src/transports/tauri.js';
import { startApp } from '../../../packages/core/src/ui/app.js';

createBridge({
  transport: createTauriTransport(),
  platform: 'win',
  resourceBase: 'http://mdvfile.localhost',
  nativeEditFallback: true,
  forwardMenuKeys: true,
});

startApp({ selftest: () => import('../../../src/renderer/selftest.js') });
