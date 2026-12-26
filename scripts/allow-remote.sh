#!/bin/sh
# One-time setup. Lets the person at this computer read the Vizio remote.
# Usage:  sudo ./scripts/allow-remote.sh

set -eu

if [ "$(id -u)" -ne 0 ]; then
  echo "This needs sudo, because it installs a device rule."
  echo "Run:"
  echo "  sudo $0"
  exit 1
fi

here=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
rule_src="$here/60-vizio-remote.rules"
rule_dst="/etc/udev/rules.d/60-vizio-remote.rules"

if [ ! -f "$rule_src" ]; then
  echo "Missing $rule_src"
  exit 1
fi

cp "$rule_src" "$rule_dst"
udevadm control --reload-rules

# Re-apply the rule to the remote only, so other keyboards are left alone.
found=0
for ev in /sys/class/input/event*; do
  [ -e "$ev/device/name" ] || continue
  name=$(cat "$ev/device/name")
  case "$name" in
    XRT*)
      udevadm trigger --action=add "$ev"
      echo "Allowed: $name"
      found=1
      ;;
  esac
done

if [ "$found" -eq 0 ]; then
  echo "The rule is installed. The remote was not connected, so press a button on it and run the helper again."
else
  echo "Done. You can start the helper with:  ./remote"
fi
