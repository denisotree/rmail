#!/usr/bin/env python3
"""The verify-*.py scripts must also pass when TMPDIR is inside the checkout.

Local runs keep temp files in <repo>/.tmp. Applying a patch to a tree there
used to skip every file without an error, because git found the checkout
around the tree. This applies a patch the way the scripts do, offline, and
checks that no script calls `git apply` except through verify_common.
"""

import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parent
ROOT = SCRIPTS.parent
sys.path.insert(0, str(SCRIPTS))
import verify_common

PATCH = """\
diff --git a/crates/demo/src/lib.rs b/crates/demo/src/lib.rs
--- a/crates/demo/src/lib.rs
+++ b/crates/demo/src/lib.rs
@@ -1 +1 @@
-old
+new
"""


class VerifyInRepoTmp(unittest.TestCase):
    def test_patch_applies_to_a_tree_under_the_checkout_tmp(self):
        scratch = ROOT / ".tmp"
        scratch.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=scratch) as directory:
            tree = Path(directory) / "tree"
            source = tree / "crates/demo/src/lib.rs"
            source.parent.mkdir(parents=True)
            source.write_text("old\n")
            patch = Path(directory) / "demo.patch"
            patch.write_text(PATCH)
            verify_common.git_apply(patch, tree)
            self.assertEqual(source.read_text(), "new\n")

    def test_scripts_apply_patches_only_through_the_helper(self):
        direct = [
            path.name
            for path in SCRIPTS.glob("verify-*.py")
            if re.search(r"git\W{1,8}apply", path.read_text())
        ]
        self.assertEqual(direct, [])


if __name__ == "__main__":
    unittest.main()
