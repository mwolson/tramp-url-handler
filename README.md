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

## Emacs-side dispatch

When `tramp-url-dispatch` or `my-tramp-url-dispatch` is defined in Emacs,
`tramp-open` calls it with `(METHOD USER HOST PATH KIND LINE COLUMN)` instead of
running the built-in fallback opener. This lets your Emacs config rewrite
methods (for example mapping `"ssh"` to `"sshx"` globally or per host) or
customize how files and directories open. Set `TRAMP_OPEN_DISPATCH_FN` to call
a different Elisp function name.

## Install

Requires Python 3.10+ and `emacsclient`.

```bash
git clone git@github.com:mwolson/tramp-url-handler.git ~/devel/projects/tramp-url-handler
~/devel/projects/tramp-url-handler/scripts/install
```

What `scripts/install` sets up:

- Symlinks `bin/tramp-open` to `~/.local/bin/tramp-open`.
- **Linux:** installs `~/.local/share/applications/tramp-handler.desktop` and
  registers it for `x-scheme-handler/tramp` via `xdg-mime`.
- **macOS:** creates `~/Applications/TRAMP URL Handler.app` with
  `CFBundleURLSchemes` set to `tramp` and registers it with Launch Services.

## Testing

```bash
python3 -m unittest discover -s test
```

Dry-run or inspect the resolved TRAMP path without launching Emacs:

```bash
tramp-open --print-tramp 'tramp://sshx/mwolson@zbook26.local/home/mwolson/dotfiles?kind=dir'
tramp-open --dry-run 'tramp://sshx/mwolson@zbook26/home/mwolson/dotfiles?kind=dir'
```

Open through the OS scheme handler:

```bash
# Linux
xdg-open 'tramp://sshx/mwolson@zbook26/home/mwolson/dotfiles?kind=dir'

# macOS
open 'tramp://sshx/mwolson@zbook26/home/mwolson/dotfiles?kind=dir'
```

## T3 Code integration

Opening a remote thread in Emacs Client from T3 Code requires teaching T3 Code
about the `emacsclient` editor and `tramp://` remote URL shape (see
[mwolson/t3code#193](https://github.com/mwolson/t3code/pull/193)):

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
     return `${scheme}://sshx/${trampDestination}${encodedTrampPath}${query}`;
   }
   ```

2. Allow `tramp://sshx/[user@]host/path` in `isRemoteEditorUrl` in
   `apps/desktop/src/electron/ElectronShell.ts`.

With that change in place and `tramp-url-handler` installed on each viewing
machine, clicking **Open in Emacs Client** on a remote thread opens Magit over
TRAMP in your local Emacs Client frame.

## Configuration

Environment variables read by `bin/tramp-open`:

- `TRAMP_OPEN_EMACSCLIENT`: explicit path to `emacsclient` (defaults to `PATH`,
  then `/opt/homebrew/bin/emacsclient`, `/usr/local/bin/emacsclient`,
  `/usr/bin/emacsclient`).
- `TRAMP_OPEN_METHOD`: override the TRAMP method from the URL (`sshx`, `ssh`,
  `scp`, or `scpx`).
- `TRAMP_OPEN_RESOLVE_SSH_ALIAS`: set to `0` to keep `.local` hostnames as-is
  instead of matching `~/.ssh/config` aliases.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
