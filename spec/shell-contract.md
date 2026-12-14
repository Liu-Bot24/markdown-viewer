# MD Viewer Shell Contract (v1)

本约定定义了共享前端（`packages/core` + `packages/bridge`）与各原生桌面壳（`shells/mac` Swift/WKWebView、`shells/win` Rust/Tauri 2/WebView2）之间的接口边界。

设计原则：**壳尽量薄，逻辑尽量留在共享 JS 中**。分页、排序、年份跳转、`resolveHref` 候选生成全部在 `packages/bridge` 完成，原生壳只负责 OS 原语（文件系统、编码写入、文件监视、菜单、对话框、剪贴板、自定义协议、单实例、窗口与拖放）。

---

## 1. 原生命令（Native IPC）

前端通过 `transport.invoke(ch, args)` 调用原生命令，参数和返回值均为 JSON（UTF-8）。

- macOS（WKWebView）：`window.webkit.messageHandlers.mdv.postMessage({ ch, args })`
- Windows（Tauri 2）：`invoke('mdv', { ch, args })`

| 命令 `ch` | 参数 `args` | 返回值 | 说明 |
|---|---|---|---|
| `state:get` | `[]` | `{ settings, recent, rootFolder, session, version, isSelftest, hasInitialTargets, homeDir }` | 兼容 `%APPDATA%\MD Viewer\state.json`（Win）与 `Application Support/MD Viewer/state.json`（Mac） |
| `state:patch` | `[partial]` | `true` | `settings` 浅合并；`settings.theme` 变更时同步原生窗口主题；`settings` 变更时重建菜单 |
| `recent:add` | `[path]` | `string[]` | 最多保留 30 条；Win 去重忽略大小写；同时重建菜单 |
| `recent:remove` | `[path]` | `string[]` | 同上 |
| `renderer:ready` | `[]` | `true` | 冲洗启动期积压的 `open-targets` 事件；Win 在此时显示主窗口避免白屏闪烁 |
| `fs:stat` | `[path]` | `{ ok: true, isFile, isDir, size, mtimeMs }` 或 `{ ok: false, code }` | 跟随符号链接/junction |
| `fs:list` | `[dir, details: boolean]` | `{ ok: true, entries: [{ name, isDir, size?, mtimeMs? }] }` 或 `{ ok: false, code, entries: [] }` | 原始条目：跳过 `.` 开头的文件名；符号链接按目标类型判断；不做排序、分页或 Markdown 过滤 |
| `fs:kinds` | `[paths: string[]]` | `('file' \| 'dir' \| null)[]` | 按输入顺序返回每个路径的类型（跟随链接） |
| `fs:write` | `[path, { text, encoding, expectHash, allowConflict, allowLossy }]` | `{ ok: true, hash, mtimeMs, size }` 或 `{ ok: false, code, message? }` | 写入语义见第 4 节 |
| `fs:watch` | `[path]` | `true` | 引用计数监视；Win 按小写路径去重；需兼容原子保存（写临时文件再改名）并防抖（~120 ms） |
| `fs:unwatch` | `[path]` | `true` | 引用计数归零时释放监视 |
| `shell:openExternal` | `[url]` | `boolean` | 仅允许 `http:`、`https:`、`mailto:` |
| `shell:reveal` | `[path]` | `boolean` | 在资源管理器 / 访达中定位选中 |
| `shell:openPath` | `[path]` | `string`（空串成功，非空为错误消息） | 危险可执行/脚本扩展名须先弹窗确认 |
| `shell:openWith` | `[path]` | `boolean` | 弹出系统「打开方式」选择框 |
| `clipboard:write` | `[text]` | `boolean` | 写入系统纯文本剪贴板 |
| `clipboard:read` | `[]` | `string` | 读取系统纯文本剪贴板（供无原生 paste API 的 WebView 实现 `edit:native('paste')`） |
| `dialog:open` | `['file' \| 'folder']` | `boolean` | 选定后通过 `open-targets` 事件投递，不通过返回值传递 |
| `menu:context` | `[items]` | `string \| null` | 原生右键菜单；`items` 元素为 `{ type: 'separator' }` 或 `{ id, label, enabled? }`；取消返回 `null` |
| `dialog:ask` | `[{ type?, title?, message, detail?, buttons, defaultId?, cancelId? }]` | `number` | 返回被点击按钮的 0-based 序号（最多 3 个按钮） |
| `win:close` | `[]` | `true` | 页面处理完未保存文档后请求关闭窗口 |
| `pdf:export` | `[{ name, dir }]` | `{ ok: true, path } \| { ok: false, code: 'ECANCELED' \| 'EIO', message? }` | 弹出保存对话框（默认文件名 `name`、默认目录 `dir`），再把页面按打印样式（A4）写成 PDF；页面先调用 `prepareForPrint()` 载入全部图片和图表 |
| `edit:native` | `['cut' \| 'copy' \| 'paste']` | `boolean` | 剪切/复制/粘贴 |
| `zoom:step` | `[-1 \| 0 \| 1]` | `number` | 按档位 `[0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3]` 调整并持久化，发出 `menu` 事件 `zoom-changed` |
| `zoom:get` | `[]` | `number` | 返回当前缩放系数 |

---

## 2. 同源 HTTP 资源接口（自定义协议）

壳通过自定义协议为 WebView 提供前端页面及本地只读资源：

- macOS：`mdvapp://app/...`（同源相对路径 `/@file/...`、/@read/...）
- Windows（Tauri 2）：前端由 Tauri 默认资产源 `http://tauri.localhost/` 提供，本地只读文件由异步自定义协议 `mdvfile`（`http://mdvfile.localhost/@file/...`、`http://mdvfile.localhost/@read/...`）提供，携带 `Access-Control-Allow-Origin: http://tauri.localhost` 与 `Access-Control-Expose-Headers: X-Mdv-Mtime, X-Mdv-Size, X-Mdv-Hash, Content-Range, Accept-Ranges`（通过 `createBridge({ resourceBase: 'http://mdvfile.localhost' })` 无缝接入）

| 路由 | 方法 | 行为 |
|---|---|---|
| `/@file/<encoded-path>` | `GET` / `HEAD` | 读取本地文件（图片、视频、音频等）。**必须支持 HTTP `Range`**（返回 `206 Partial Content` 或 `416 Range Not Satisfiable`），开放式 Range（`bytes=N-`）单次最多返回 `8 MiB`；响应头含 `Accept-Ranges: bytes`、`Content-Type`、`Content-Length`、`Cache-Control: no-store`。拒绝路径中包含 `..` 段 |
| `/@read/<encoded-path>` | `GET` / `HEAD` | 读取文档原始字节（最大 `64 MiB`）。成功返回 `200`，响应头包含 `X-Mdv-Mtime`（毫秒）、`X-Mdv-Size`（字节数）、`X-Mdv-Hash`（SHA-256 小写十六进制）。失败返回 JSON `{ ok: false, code, message?, size? }`：不存在 `404`/`ENOENT`，无权限 `403`/`EACCES`，目录 `400`/`EISDIR`，超限 `413`/`ETOOBIG` |
| 其他路径 | `GET` / `HEAD` | 前端打包静态资源（`index.html`、`app.js`、`worker.js`、`app.css`、`chunks/*`、`fonts/*`） |

### 路径编码规则

JS 层路径始终保持原生格式（Windows `D:\a\b.md` / `\\host\share\x.md`，POSIX `/Users/a/b.md`）。拼接到 `/@file` 或 `/@read` 时：

1. **Windows 盘符路径** `D:\a b\#\x.md` → `/@file/D%3A/a%20b/%23/x.md`（每段 `encodeURIComponent`）
2. **Windows UNC 路径** `\\host\share\a.md` → `/@file/@unc/host/share/a.md`
3. **POSIX 绝对路径** `/Users/a/中文.md` → `/@file/Users/a/%E4%B8%AD%E6%96%87.md`

原生端按段 percent-decode，**拒绝任何等于 `..` 的段**：
- 首段为 `@unc` → 还原为 `\\<host>\<share>\...`（要求至少 3 段：`@unc`、host、share）
- 首段匹配 `/^[a-zA-Z]:$/` → 还原为 `<drive>\<rest...>`
- 其他 → 还原为 `/<segs...>`

---

## 3. 原生事件（Native -> JS）

通过 `window.__mdvEmit(ch, payload)` 或 Tauri `emit('mdv', { ch, payload })` 投递：

| 事件 `ch` | `payload` | 说明 |
|---|---|---|
| `open-targets` | `{ targets: [{ path, anchor }], folder: string \| null, newTab: boolean }` | 目录位置参数由壳归入 `folder` |
| `menu` | `{ cmd: string, arg?: any }` | 命令集：`about`, `back`, `close-tab`, `copy-path`, `find`, `find-next`, `find-prev`, `forward`, `next-tab`, `open-default`, `open-with`, `prev-tab`, `redo`, `reload`, `reopen-tab`, `replace`, `reveal`, `save`, `scroll-bottom`, `scroll-top`, `select-all`, `set-ref-click`, `toggle-chat-view`, `toggle-edit`, `toggle-inline-media`, `toggle-outline`, `toggle-sidebar`, `toggle-split`, `toggle-width`, `undo`, `recent-changed`, `zoom-changed` |
| `file-changed` | `{ path: string, type: 'change' \| 'unlink' }` | 被监视文件变更或删除 |
| `drag-state` | `{ over: boolean }` | 原生接管拖放时驱动 `#drop-overlay` 遮罩显隐 |

---

## 4. `fs:write` 编码与冲突语义

三端（Node `textfile.js`、Swift `TextFile.swift`、Rust `textfile.rs`）必须通过 `spec/vectors/textfile.json` 中的同一组测试向量：

1. 支持编码：`UTF-8`、`UTF-8 BOM`、`UTF-16 LE`（含 BOM `FF FE`）、`UTF-16 BE`（含 BOM `FE FF`）、`GB18030`。
2. 冲突检测（当 `!allowConflict`）：
   - 传了非空 `expectHash` 但磁盘文件不存在 → `{ ok: false, code: 'EGONE' }`
   - 磁盘文件存在但 `sha256(current) !== expectHash` → `{ ok: false, code: 'ECONFLICT' }`
3. 目标编码可逆性检测：将 `text` 按 `encoding` 编码为 `bytes`，编码失败或 `decodeText(bytes).text !== text` → `{ ok: false, code: 'ELOSSY' }`。
4. 源文件无损性检测（当 `!allowLossy && current && sha256(current) === expectHash`）：将 `current` 解码再按 `encoding` 重编码，结果与 `current` 字节不等 → `{ ok: false, code: 'ELOSSY_ORIG' }`。
5. **原地写入**（不替换 inode / ACL / 硬链接），返回新的 `{ ok: true, hash, mtimeMs, size }`。
