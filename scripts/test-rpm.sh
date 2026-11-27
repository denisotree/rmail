#!/usr/bin/env bash
# Run only in a disposable container of a supported RPM distribution (Fedora,
# openSUSE or an Enterprise Linux rebuild): installs packages and a test user.
# Installs the release RPM directly, as users do (`dnf install ./rmail.rpm`).
# The RPM is unsigned, so the install skips the signature check; the checksums
# and attestations of the release cover the bytes.
# Usage: bash scripts/test-rpm.sh /absolute/path/rmail.rpm /results
set -euo pipefail

# shellcheck disable=SC1091
. /etc/os-release
case " $ID ${ID_LIKE:-} " in
  *" suse "* | *" opensuse "*) family=suse ;;
  *" fedora "* | *" rhel "*) family=fedora ;;
  *)
    printf 'Unsupported distribution: %s\n' "$ID" >&2
    exit 1
    ;;
esac
# Weak dependencies stay off so they cannot hide missing requirements.
install_packages() {
  if [[ "$family" == suse ]]; then
    zypper --non-interactive install --no-recommends "$@"
  else
    dnf install -y --setopt=install_weak_deps=False "$@"
  fi
}
# zypper refuses an unsigned local RPM unless told to go on; dnf accepts one.
install_rpm_file() {
  if [[ "$family" == suse ]]; then
    zypper --non-interactive --no-gpg-checks install --no-recommends "$1"
  else
    install_packages "$1"
  fi
}
remove_packages() {
  if [[ "$family" == suse ]]; then
    zypper --non-interactive remove "$@"
  else
    dnf remove -y "$@"
  fi
}
printf 'Testing on %s\n' "${PRETTY_NAME:-$ID}"

project_dir="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
package="$(realpath "${1:?The RPM file is required}")"
results="$(realpath "${2:?Results directory is required}")"
mkdir -p "$results"
if rpm -q rmail-client; then
  printf 'Expected a clean container without rmail-client installed.\n' >&2
  exit 1
fi
test -f "$package"
# The artifact for this architecture must be the one this container runs.
test "$(rpm -qp --queryformat '%{ARCH}' "$package")" = "$(uname -m)"

rpm -qip "$package"
rpm -qp --requires "$package" | tee "$results/requires.txt"
# Resolve dependencies before adding any test tools. Build packages and weak
# dependencies must not hide missing runtime requirements.
install_rpm_file "$package"
rpm -V rmail-client
test -x /usr/bin/rmail
test -f /usr/lib64/rmail/libpdfium.so
rpm -qa | sort > "$results/installed-packages.txt"

# Exercise dynamically loaded libraries and the installed PDF worker before
# desktop test dependencies can supply libraries missing from our Requires.
if [[ "$family" == suse ]]; then
  install_packages python3 shadow util-linux
else
  install_packages python3 shadow-utils util-linux
fi
python3 - <<'PY'
import ctypes

for library in (
    "libfontconfig.so.1", "libX11.so.6", "libX11-xcb.so.1",
    "libXcursor.so.1", "libXi.so.6", "libwayland-client.so.0",
    "libxkbcommon.so.0", "libxkbcommon-x11.so.0",
):
    ctypes.CDLL(library)
    print(f"Loaded runtime library: {library}")
PY
useradd --create-home rmail-rpm-test
chown rmail-rpm-test:rmail-rpm-test "$results"
runuser -u rmail-rpm-test -- python3 "$project_dir/scripts/test-pdf-preview.py" \
  /usr/bin/rmail "$results/pdf-preview.png"

# Enterprise Linux 10 dropped the X server, Xvfb included, and runs X11
# programs through Xwayland, so it checks Wayland startup only.
x11=1
if [[ "$family" == suse ]]; then
  install_packages AppStream desktop-file-utils dbus-1-daemon \
    xorg-x11-server-Xvfb xvfb-run xauth weston
elif [[ "$ID" == fedora ]]; then
  install_packages appstream desktop-file-utils dbus-daemon \
    xorg-x11-server-Xvfb xorg-x11-xauth weston
else
  # Enterprise Linux ships weston in EPEL, which needs CodeReady Builder.
  dnf install -y dnf-plugins-core epel-release
  dnf config-manager --set-enabled crb
  install_packages appstream desktop-file-utils dbus-daemon weston
  x11=0
fi
desktop-file-validate /usr/share/applications/io.github.denisotree.rmail.desktop
appstreamcli validate --no-net /usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml

# Require an actual rendered frame and a successful exit, rather than treating
# an application that hangs for 15 seconds as a successful launch.
startup=(python3 "$project_dir/scripts/benchmark-startup.py"
  --binary /usr/bin/rmail --rounds 1 --settle-seconds 0 --idle-seconds 1)
if ((x11)); then
  # Ask for the 24-bit screen desktops use. openSUSE's xvfb-run defaults to an
  # 8-bit one, which softbuffer cannot draw to.
  runuser -u rmail-rpm-test -- dbus-run-session -- xvfb-run -a -s '-screen 0 1280x1024x24' \
    "${startup[@]}" --output "$results/x11.json"
fi

# system-temp-ok: a disposable container; the test user owns this directory, as its XDG_RUNTIME_DIR.
runtime_dir="$(mktemp -d)"
chown rmail-rpm-test:rmail-rpm-test "$runtime_dir"
runuser -u rmail-rpm-test -- env XDG_RUNTIME_DIR="$runtime_dir" \
  weston --backend=headless --renderer=pixman --socket=wayland-rpm --idle-time=0 \
  --no-config > "$results/wayland-compositor.log" 2>&1 &
weston_pid=$!
trap 'kill "$weston_pid" 2>/dev/null || true; wait "$weston_pid" 2>/dev/null || true; rm -rf "$runtime_dir"' EXIT
for ((attempt = 0; attempt < 100; attempt++)); do
  if [[ -S "$runtime_dir/wayland-rpm" ]]; then break; fi
  if ! kill -0 "$weston_pid" 2>/dev/null; then
    cat "$results/wayland-compositor.log" >&2
    exit 1
  fi
  sleep 0.1
done
test -S "$runtime_dir/wayland-rpm"
runuser -u rmail-rpm-test -- env -u DISPLAY \
  XDG_RUNTIME_DIR="$runtime_dir" WAYLAND_DISPLAY=wayland-rpm \
  dbus-run-session -- "${startup[@]}" --output "$results/wayland.json"

remove_packages rmail-client
if rpm -q rmail-client; then exit 1; fi
test ! -e /usr/bin/rmail
test ! -e /usr/lib64/rmail
test ! -e /usr/share/applications/io.github.denisotree.rmail.desktop
test ! -e /usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml
if ((x11)); then
  printf 'RPM installation, PDF rendering, X11/Wayland startup and removal passed.\n'
else
  printf 'RPM installation, PDF rendering, Wayland startup and removal passed.\n'
fi
