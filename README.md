# tramp-url-handler

OS-level `tramp://` URL scheme handler for Linux and macOS that opens remote
directories and files in GNU Emacs (Client) over TRAMP.

- **Directories:** opens `magit-status` when the remote directory is inside a
  Git repository, falling back to `dired` otherwise.
- **Files:** opens the remote file with `find-file`, jumping to optional
  line and column positions.
- **SSH aliases:** automatically maps `<host>.local` to `<host>` when an exact
  `Host <host>` entry exists in `~/.ssh/config` (set
  `TRAMP_OPEN_RESOLVE_SSH_ALIAS=0` to disable).

## URL format

```text
tramp://<method>/[user@]<host>/<absolute-path>[?kind=dir|file&line=N&col=N]
```

Allowed methods: `rpc`, `ssh`, `sshx`, `scp`, `scpx`. Passwords, ports, control
characters, and TRAMP multi-hop pipes (`|`) are rejected.

Examples:

```text
tramp://ssh/mwolson@zbook26/home/mwolson/dotfiles?kind=dir
tramp://ssh/mwolson@zbook26/home/mwolson/dotfiles/README.md?kind=file&line=12&col=1
```

## Emacs configuration

Install the bundled `tramp-url.el` package via `use-package :vc` (Emacs 29+):

```elisp
(use-package tramp-url
  :vc (:url "https://github.com/mwolson/tramp-url-handler"
       :main-file "tramp-url.el")
  :defer t
  :custom
  ;; Optional: rewrite methods globally or per host (host matches take precedence)
  (tramp-url-method-alist '(("ssh" . "rpc")
                            ("esxi-lab" . "sshx"))))
```

`tramp-url-dispatch` is autoloaded, so `:defer t` adds no startup overhead.
When `tramp-url-dispatch` is defined in Emacs, `tramp-open` calls it with
`(METHOD USER HOST PATH KIND LINE COLUMN)` instead of running the built-in
fallback opener. Set `TRAMP_OPEN_DISPATCH_FN` to call a different Elisp
function name.

### Emacs options (`M-x customize-group RET tramp-url RET`)

- `tramp-url-method-alist` (`defcustom`, default `nil`): alist of
  `(MATCH . NEW-METHOD)` entries that rewrite incoming TRAMP methods before
  opening. A hostname match takes precedence over a method match, so
  `'(("ssh" . "rpc") ("esxi-lab" . "sshx"))` routes all `ssh` links through
  `rpc` (`tramp-rpc`) while keeping `esxi-lab` on `sshx`.
- `tramp-url-open-function` (`defcustom`, default `#'tramp-url-open-default`):
  function called by `tramp-url-dispatch` with `(TRAMP-PATH KIND LINE COLUMN)`
  after method rewriting. `tramp-url-open-default` opens files with `find-file`
  (jumping to 1-based `LINE` and `COLUMN` when provided) and directories with
  `magit-status-setup-buffer` when inside a Git repo or `dired` otherwise.

Both options can be configured via `use-package`'s `:custom`, `setopt`, or
`M-x customize-group`.

## Install

Requires `emacsclient` (no Python runtime needed).

### Prebuilt binary via `mise` (recommended)

Prebuilt release archives are published for Linux (`x86_64`, `x86_64-musl`,
`aarch64`) and macOS (`aarch64`):

```bash
mise use -g github:mwolson/tramp-url-handler
tramp-open --install-handler
```

Or in `mise.toml`:

```toml
"github:mwolson/tramp-url-handler" = { version = "latest", rename_exe = "tramp-open", os = ["linux", "macos/arm64"] }
```

### Build from source

Requires Rust (`cargo`):

```bash
cargo install --git https://github.com/mwolson/tramp-url-handler
tramp-open --install-handler
```

Or from a local checkout (or via `M-x tramp-url-install-os-handler` after
installing `tramp-url.el` with `use-package :vc`):

```bash
git clone git@github.com:mwolson/tramp-url-handler.git ~/devel/projects/tramp-url-handler
~/devel/projects/tramp-url-handler/scripts/install
```

What `tramp-open --install-handler` sets up:

- Links `~/.local/bin/tramp-open` to the installed binary (preferring mise's
  `latest` symlink when installed via mise so upgrades stay live with zero shim
  overhead).
- **Linux:** installs `~/.local/share/applications/tramp-handler.desktop` and
  registers it for `x-scheme-handler/tramp` via `xdg-mime`.
- **macOS:** creates `~/Applications/TRAMP URL Handler.app` with
  `CFBundleURLSchemes` set to `tramp` and registers it with Launch Services.

## Testing

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
emacs -Q --batch -L . -l test/test_tramp_url.el -f ert-run-tests-batch-and-exit
```

Dry-run or inspect the resolved TRAMP path without launching Emacs:

```bash
tramp-open --print-tramp 'tramp://ssh/mwolson@zbook26.local/home/mwolson/dotfiles?kind=dir'
tramp-open --dry-run 'tramp://ssh/mwolson@zbook26/home/mwolson/dotfiles?kind=dir'
```

Open through the OS scheme handler:

```bash
# Linux
xdg-open 'tramp://ssh/mwolson@zbook26/home/mwolson/dotfiles?kind=dir'

# macOS
open 'tramp://ssh/mwolson@zbook26/home/mwolson/dotfiles?kind=dir'
```

## T3 Code integration

Opening a remote thread in Emacs Client from T3 Code requires teaching T3 Code
about the `emacsclient` editor and `tramp://` remote URL shape (see
[#193 open-in-emacs-client](https://github.com/mwolson/t3code/pull/193)):

1. Add `remoteScheme: "tramp"` to the `emacsclient` editor entry in
   `packages/contracts/src/editor.ts` and format remote URLs in
   `buildRemoteOpenUrl`:

   ```ts
   if (input.editor === "emacsclient") {
     const encodedTrampPath = rootedPath.split("/").map(encodeURIComponent).join("/");
     const trampDestination =
       input.username === undefined
         ? encodedHost
         : `${encodeURIComponent(input.username)}@${encodedHost}`;
     const query = input.isFile ? "?kind=file" : "?kind=dir";
     return `${scheme}://ssh/${trampDestination}${encodedTrampPath}${query}`;
   }
   ```

2. Allow `tramp://(ssh|sshx)/[user@]host/path` in `isRemoteEditorUrl` in
   `apps/desktop/src/electron/ElectronShell.ts`.

With that change in place and `tramp-url-handler` installed on each viewing
machine, clicking **Open in Emacs Client** on a remote thread opens Magit over
TRAMP in your local Emacs Client frame.

## Configuration

Environment variables read by `tramp-open`:

- `TRAMP_OPEN_EMACSCLIENT`: explicit path to `emacsclient` (defaults to `PATH`,
  then `/opt/homebrew/bin/emacsclient`, `/usr/local/bin/emacsclient`,
  `/usr/bin/emacsclient`).
- `TRAMP_OPEN_METHOD`: override the TRAMP method from the URL (`rpc`, `ssh`,
  `sshx`, `scp`, or `scpx`).
- `TRAMP_OPEN_DISPATCH_FN`: override the Emacs dispatch function symbol name.
- `TRAMP_OPEN_RESOLVE_SSH_ALIAS`: set to `0` to keep `.local` hostnames as-is
  instead of matching `~/.ssh/config` aliases.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
