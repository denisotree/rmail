"""Shared by the verify-<crate>.py scripts that rebuild a vendored crate."""

import os
from pathlib import Path
import subprocess


def git_apply(patch, tree, *options):
    """Apply a patch to a rebuilt crate tree, whatever TMPDIR is.

    Local runs keep temp files in <repo>/.tmp. Git would find the checkout
    around such a tree and limit the patch to that subdirectory of it,
    silently skipping every file, so it must not look above the tree's parent.
    """
    subprocess.run(
        ["git", "apply", *options, str(patch)], check=True, cwd=tree,
        env={**os.environ, "GIT_CEILING_DIRECTORIES": str(Path(tree).parent)},
    )
