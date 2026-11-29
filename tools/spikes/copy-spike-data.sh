#!/bin/sh
# Spike data (P0-10, #11), run by an Xcode build phase of the macOS app.
#
# The macOS app runs in the App Sandbox, so it can't read the fixtures in the
# repo. This copies the generated 10k chat and the voice tones into the app
# bundle, which the app can always read:
#   Contents/Resources/spike-data/fixtures/generated/tenk/
#   Contents/Resources/spike-data/fixtures/voice/
# Debug and Profile builds only, and only when `just fixtures` has run.
# Release builds never get them. #73 removes this script and its build phase.
set -eu

[ "${CONFIGURATION:-}" = "Release" ] && exit 0
fixtures="$SRCROOT/../../tools/fixtures"
[ -f "$fixtures/generated/tenk/messages.jsonl" ] || exit 0

dest="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/spike-data/fixtures"
mkdir -p "$dest/generated/tenk" "$dest/voice"
rsync -a --delete "$fixtures/generated/tenk/" "$dest/generated/tenk/"
rsync -a --delete --include='*.ogg' --exclude='*' "$fixtures/voice/" "$dest/voice/"
