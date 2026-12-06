// macOS desktop entry: install the WKWebView bridge, then start the shared app.
import { installBridge } from './mdv-bridge.js';
import { startApp } from '../../../packages/core/src/ui/app.js';

installBridge();
startApp();
