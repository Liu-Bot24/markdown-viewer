// macOS desktop entry: install the shared bridge over WKWebView, then start the app.
import { createBridge } from '../../../packages/bridge/src/bridge.js';
import { createWebKitTransport } from '../../../packages/bridge/src/transports/webkit.js';
import { startApp } from '../../../packages/core/src/ui/app.js';

createBridge({
  transport: createWebKitTransport(),
  platform: 'mac',
});
startApp();
