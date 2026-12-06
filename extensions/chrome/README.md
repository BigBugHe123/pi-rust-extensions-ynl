# pi-ext-chrome

Created 2026-10-30. Last updated 2026-12-04.

Controls Google Chrome from pi through the Chrome DevTools Protocol (CDP) over a WebSocket. The extension connects to a Chrome that listens on a remote debugging port. If no Chrome answers, it can start Chrome with a managed profile. The tools are available by default.

Tool and parameter names follow the upstream `pi-chrome` package. The upstream package uses a companion Chrome extension and a loopback bridge. This crate uses CDP directly, so it needs no Chrome extension.

## Authorization

- At session start, all `chrome_*` tools are active by default, including in non-interactive sessions.
- `/chrome authorize [15m|30m|2h|<minutes>|indefinite]` asks for confirmation, then adds the tools. The default comes from `defaultAuthorizeMinutes`. The maximum is 7 days.
- `/chrome disable` (also available as `/chrome revoke`), or the end of the time limit, removes the tools and closes the tabs that this session opened.
- A tool call in a locked session returns an error and opens no connection.
- Without an interactive UI, `/chrome authorize` fails and the tools stay locked.
- Each change writes a `pi-chrome-tool-change` session entry. Explicit permission changes persist when the same session reloads or resumes. New and forked sessions start with Chrome tools enabled.
- While authorized, `before_agent_start` adds the system prompt section `chrome-profile-bridge`. It states the rules the tool schemas share: the default tab, the `targetId`, `urlIncludes`, and `titleIncludes` selectors, element targets (`uid`, `selector`, `x`/`y`), and `background`.
- The status bar shows `● Chrome · <time> left`.

## Tools

With no `targetId`, `urlIncludes`, or `titleIncludes`, a tool uses the session's own tab and creates it on first use. The tools do not touch the user's other tabs unless a selector names them.

| Tool | Use |
| --- | --- |
| `chrome_launch` | Connect, or start the managed profile. `port`, `url`, `userDataDir`, `headless`. `useDefaultProfile` returns an error because Chrome blocks remote debugging of the default profile. |
| `chrome_tab` | `action`: `list`, `new`, `activate`, `close`, `version`. |
| `chrome_snapshot` | Title, URL, visible elements with stable uids (`data-pi-uid`), and page text. `mode`: `auto`, `interactive`, `forms`, `pageMap`, `text`, `changes`, `full`. Also `query`, `maxElements`, `maxTextChars`, `containingText`, `roleFilter`, `nearUid`. |
| `chrome_find` | `chrome_snapshot` with a required `query`. |
| `chrome_navigate` | `url`, `waitUntilLoad`, `timeoutMs`, `initScript`. |
| `chrome_evaluate` | `expression`, `awaitPromise`. |
| `chrome_wait_for` | `kind` (`selector` or `expression`), `value`, `timeoutMs`, `intervalMs`. |
| `chrome_click` | `uid`, `selector`, or `x`/`y`. Moves the pointer before clicking. See [Click motion](#click-motion) for `moveMouse`, `jitterPx`, and `domFallback`. |
| `chrome_type` | `text` at the end of the field. `replace`, `perCharacter`, `pressEnter`. |
| `chrome_fill` | Replaces the field value. `submit` presses Enter. |
| `chrome_key` | `key` and `modifiers` (`shiftKey`, `ctrlKey`, `altKey`, `metaKey`). |
| `chrome_hover` | Moves the mouse to a uid, selector, or point. |
| `chrome_scroll` | Mouse wheel events: `deltaY`, `deltaX`, `steps`. |
| `chrome_upload_file` | `paths` for an `<input type=file>` through `DOM.setFileInputFiles`. |
| `chrome_screenshot` | `path`, `format` (`png` or `jpeg`), `quality`, `fullPage`, `retentionDays`. |
| `chrome_cdp` | One raw CDP method with `params` and `timeoutMs`. `Browser.*` and `Target.*` run on the browser connection. Other methods run on the tab. |
| `chrome_cdp_targets` | Lists all CDP targets. |

Input tools accept `includeSnapshot` and `maxElements` to return a new snapshot after the action.

Background mode is off by default. When enabled, new tabs open in the background, and the extension blocks `chrome_tab activate`, `Page.bringToFront`, and `Target.activateTarget`. Page tools can still work on the target tab, including navigation and snapshots.

Default screenshots go to `<cwd>/.pi/chrome-screenshots/<epoch-ms>.<format>`. The extension deletes default-folder captures older than `retentionDays` (default 7) and keeps the newest 20. It deletes only files whose names it made. It does not prune explicit paths.

### Click motion

`chrome_click` remembers the last position sent by the extension for each tab on the current browser connection. The first movement starts near the viewport center. The extension chooses the landing point before moving, uses a minimum-jerk speed profile, and blends a small correction into the end of the path. It checks the offset point again before clicking because hover can change the page. `chrome_hover` and the clicks used to focus fields also update the starting position for the next click. [Flash and Hogan, 1985](https://bpb-us-e1.wpmucdn.com/sites.mit.edu/dist/5/1384/files/2025/02/1985-the-coordination-of-arm-movements-an-experimentally-confirmed-mathematical-model.pdf)

| Parameter | Default | Use |
| --- | --- | --- |
| `uid` or `selector` | | Use an element `uid` from a fresh snapshot or a CSS selector. This works well for small targets and targets close together. |
| `x` and `y` | | Provide the approximate target center in CSS pixels from the top-left of the viewport. Let the extension choose any offset. |
| `moveMouse` | `true` | Set `false` to click the given coordinates or element center immediately, with a single move event. |
| `jitterPx` | `3` | Maximum offset from the target center, in CSS pixels from `0` to `20`. Applies when `moveMouse` is `true`. The extension uses a nearby point on the same element when one passes the hit check, and otherwise uses the center. Set `0` for an exact click with smooth movement. |
| `domFallback` | `true` | Allow a DOM `click()` when mouse input fails for a `uid` or `selector`. Set `false` to require mouse input. |

- To click an element with the default movement, pass `{"uid":"e7"}`.
- To move smoothly and land exactly at a viewport point, pass `{"x":320,"y":180,"jitterPx":0}`.
- To click that point immediately, pass `{"x":320,"y":180,"moveMouse":false}`.

## Command

`/chrome` opens a menu. Subcommands:

- `disable`: disables Chrome tools for this session and closes its tabs.
- `authorize [duration]`: re-enables Chrome tools after confirmation.
- `doctor`: config paths, project trust, endpoint, Chrome version, authorization, background mode, session tabs.
- `background on|off|toggle|status`: applies to this session. After turning it off, use `chrome_tab activate` or pass `background: false` to a page tool to focus an existing tab.
- `launch`: connects, or starts the managed profile.
- `config`: select the global or project scope, then select a key and type a new value. An empty value removes the key.

## Config

Global: `<agentDir>/ext/chrome.json`. Project: `<cwd>/.pi/ext/chrome.json`. Project keys override global keys one by one. The extension reads the project file only when the project is trusted, because it can start programs and open connections. Otherwise the extension ignores the file and shows one warning. In a git worktree without this file, the main checkout's copy applies.

| Key | Default | Use |
| --- | --- | --- |
| `mode` | `auto` | `connect` uses a running Chrome only. `launch` and `auto` start the managed profile when no Chrome answers. |
| `host` | `127.0.0.1` | DevTools host. Only loopback hosts (127.0.0.0/8, ::1, localhost) are accepted; the WebSocket URL from `/json/version` must be `ws://` on a loopback host and the same port. |
| `port` | `9222` | DevTools port. |
| `chromePath` | Found automatically | Chrome binary. `CHROME_PATH` also works. |
| `userDataDir` | `<agentDir>/ext/chrome/profile` | Managed profile folder. |
| `headless` | `false` | Start the managed Chrome with `--headless=new`. |
| `extraArgs` | `[]` | More Chrome arguments. |
| `background` | `false` | Background mode at session start. |
| `defaultAuthorizeMinutes` | `15` | Duration for `/chrome authorize` with no argument. `0` means until revoked. |
| `closeOnExit` | `true` | Close the managed Chrome at quit. |

To use your own Chrome, start it with `--remote-debugging-port=9222 --user-data-dir=<folder>` and set `mode` to `connect`.

## State

`<agentDir>/ext/chrome/`: the managed profile and `launched.json`. `launched.json` records the browser WebSocket URL of the Chrome that the extension started. At quit, the extension closes Chrome only when the connected browser has that exact URL. A different Chrome on a reused port has a different URL, so it stays open.
