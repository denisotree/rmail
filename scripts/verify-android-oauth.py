#!/usr/bin/env python3
"""Reject an invalid bundled Android OAuth ID without printing its value.

Preview APKs may omit it. Production builds require it. Local
validation cannot establish that an app is registered or that consent is allowed.
"""
import argparse
import os
import re
import sys


def verify(environment, require_all=False):
    variable = "FLECTAR_GOOGLE_ANDROID_CLIENT_ID"
    value = environment.get(variable, "").strip()
    if not value:
        if require_all:
            raise ValueError(f"Production Android build requires {variable}.")
        return
    valid = (
        re.fullmatch(r"[^\s]+\.apps\.googleusercontent\.com", value)
        and not value.lower().startswith("test.")
    )
    if not valid:
        raise ValueError(
            f"{variable} is not a valid Google application ID. "
            "Use a real app registration, or omit it for a preview without bundled sign-in."
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--require-all", action="store_true")
    args = parser.parse_args()
    try:
        verify(os.environ, args.require_all)
    except ValueError as error:
        print(error, file=sys.stderr)
        sys.exit(1)
