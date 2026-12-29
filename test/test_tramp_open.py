import importlib.machinery
import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
TRAMP_OPEN_PATH = REPO_ROOT / "bin" / "tramp-open"

loader = importlib.machinery.SourceFileLoader("tramp_open", str(TRAMP_OPEN_PATH))
spec = importlib.util.spec_from_loader(loader.name, loader)
assert spec is not None
tramp_open = importlib.util.module_from_spec(spec)
sys.modules[loader.name] = tramp_open
loader.exec_module(tramp_open)


class TrampOpenTests(unittest.TestCase):
    def test_parses_directory_url_and_builds_magit_elisp(self) -> None:
        target = tramp_open.parse_tramp_url(
            "tramp://ssh/mwolson@zbook26/home/mwolson/dotfiles?kind=dir"
        )
        self.assertEqual(target.tramp_path, "/ssh:mwolson@zbook26:/home/mwolson/dotfiles")
        self.assertEqual(target.kind, "dir")
        elisp = tramp_open.build_elisp(target)
        self.assertIn(
            '(tramp-url-dispatch "ssh" "mwolson" "zbook26" "/home/mwolson/dotfiles" "dir" nil nil)',
            elisp,
        )
        self.assertIn(
            '(my-tramp-url-dispatch "ssh" "mwolson" "zbook26" "/home/mwolson/dotfiles" "dir" nil nil)',
            elisp,
        )
        self.assertIn("(magit-status target)", elisp)
        self.assertIn("(dired target)", elisp)
        self.assertIn('"/ssh:mwolson@zbook26:/home/mwolson/dotfiles"', elisp)

    def test_explicit_dispatch_fn_and_validation(self) -> None:
        target = tramp_open.parse_tramp_url(
            "tramp://ssh/zbook26/home/mwolson/app.ts?kind=file&line=12&col=4"
        )
        elisp = tramp_open.build_elisp(target, dispatch_fn="custom-tramp-dispatch")
        self.assertIn(
            '(custom-tramp-dispatch "ssh" nil "zbook26" "/home/mwolson/app.ts" "file" 12 4)',
            elisp,
        )
        with self.assertRaises(ValueError):
            tramp_open.build_elisp(target, dispatch_fn="bad fn")

    def test_resolves_dot_local_to_ssh_config_alias(self) -> None:
        with tempfile.TemporaryDirectory() as tmpdir:
            config_file = Path(tmpdir) / "config"
            config_file.write_text(
                "# comment\nHost zbook26 gamelin23\n  User mwolson\nHost *.internal\n",
                encoding="utf-8",
            )
            aliases = tramp_open.read_ssh_config_aliases(config_file)
            self.assertEqual(aliases, {"zbook26", "gamelin23"})

        target = tramp_open.parse_tramp_url(
            "tramp://sshx/mwolson@zbook26.local/home/mwolson/devel/foo",
            ssh_aliases=aliases,
        )
        self.assertEqual(target.host, "zbook26")
        self.assertEqual(target.tramp_path, "/sshx:mwolson@zbook26:/home/mwolson/devel/foo")

    def test_parses_encoded_spaces_quotes_and_file_position(self) -> None:
        target = tramp_open.parse_tramp_url(
            "tramp://sshx/mwolson@zbook26/home/mwolson/my%20repo/foo%20%22bar%22.ts:42:7?kind=file"
        )
        self.assertEqual(target.path, '/home/mwolson/my repo/foo "bar".ts')
        self.assertEqual(target.line, 42)
        self.assertEqual(target.column, 7)
        elisp = tramp_open.build_elisp(target)
        self.assertIn('(find-file "/sshx:mwolson@zbook26:/home/mwolson/my repo/foo \\"bar\\".ts")', elisp)
        self.assertIn("(forward-line 41)", elisp)
        self.assertIn("(move-to-column 6)", elisp)

    def test_parses_query_line_and_col(self) -> None:
        target = tramp_open.parse_tramp_url(
            "tramp://ssh/maxstudio26/Users/mwolson/src/app.ts?kind=file&line=10&col=3"
        )
        self.assertIsNone(target.username)
        self.assertEqual(target.tramp_path, "/ssh:maxstudio26:/Users/mwolson/src/app.ts")
        self.assertEqual(target.line, 10)
        self.assertEqual(target.column, 3)

    def test_accepts_rpc_method(self) -> None:
        target = tramp_open.parse_tramp_url(
            "tramp://rpc/mwolson@nanashi/home/mwolson/dotfiles?kind=dir"
        )
        self.assertEqual(target.method, "rpc")
        self.assertEqual(target.tramp_path, "/rpc:mwolson@nanashi:/home/mwolson/dotfiles")

    def test_rejects_unsafe_urls(self) -> None:
        bad_urls = [
            "http://sshx/zbook26/tmp",
            "tramp://sudo/root@zbook26/etc",
            "tramp://sshx/mwolson:secret@zbook26/tmp",
            "tramp://sshx/zbook26:2222/tmp",
            "tramp://sshx/zbook26|sudo:root@zbook26/etc",
            "tramp://sshx/zbook26",
            "tramp://sshx/zbook26/tmp\n(kill-emacs)",
            "tramp://sshx/zbook26/tmp?kind=eval",
        ]
        for url in bad_urls:
            with self.subTest(url=url), self.assertRaises(ValueError):
                tramp_open.parse_tramp_url(url)

    def test_builds_emacsclient_command(self) -> None:
        target = tramp_open.parse_tramp_url("tramp://sshx/zbook26/home/mwolson/repo?kind=dir")
        cmd = tramp_open.build_emacsclient_command(target, "/usr/bin/emacsclient")
        self.assertEqual(
            cmd[:5],
            ["/usr/bin/emacsclient", "--alternate-editor=", "--reuse-frame", "-n", "--eval"],
        )


if __name__ == "__main__":
    unittest.main()
