#!/bin/sh
# Release tooling tests (macOS only; run in GitHub Actions, not on the maintainer's workstation).
set -u
[ "$(uname -s)" = Darwin ] || { echo 'These tests need macOS tools.'; exit 1; }
here=$(dirname "$0"); status=0
for t in package_test.sh sign_test.sh install_test.sh; do sh "$here/$t" || status=1; done
exit $status
