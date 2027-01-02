#!/bin/sh
# Tests for release-summary.sh, which writes SHA256SUMS.txt and the job
# summary's table of file sizes for release.yml (spec M2-15, R8). Each case
# fills a temp folder with files named like the real packages, runs the
# script, and checks its exit code, output, checksum file and table. Big files
# are sparse (dd seek), so they cost no disk. POSIX sh; needs dd and sha256sum
# or shasum.
set -u
here=$(cd "$(dirname "$0")" && pwd)
script="$here/release-summary.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

# new_case: an empty dist folder and an empty summary file.
new_case() {
  rm -rf "$tmp/dist" "$tmp/summary.md"
  mkdir -p "$tmp/dist"
  : > "$tmp/summary.md"
}

# file_of <name> <bytes>: a file of that size in dist.
file_of() {
  dd if=/dev/zero of="$tmp/dist/$1" bs=1 count=0 seek="$2" 2>/dev/null
}

# run_summary: runs the script on dist; sets $out (stdout and stderr), $code,
# $sums (SHA256SUMS.txt) and $table (the summary file).
run_summary() {
  out=$(sh "$script" "$tmp/dist" "$tmp/summary.md" 2>&1)
  code=$?
  sums=$(cat "$tmp/dist/SHA256SUMS.txt" 2>/dev/null)
  table=$(cat "$tmp/summary.md" 2>/dev/null)
}

# check <name> <condition as a shell command>: ok if it holds.
check() {
  if eval "$2"; then
    echo "ok    $1"
  else
    echo "FAIL  $1: $2 does not hold. Exit $code. Output:"
    printf '%s\n' "$out"
    echo "SHA256SUMS.txt:"
    printf '%s\n' "$sums"
    echo "Summary:"
    printf '%s\n' "$table"
    failed=1
  fi
}

# has <text> <in>: the text is in the string.
has() {
  case "$2" in *"$1"*) return 0 ;; *) return 1 ;; esac
}

# The SHA-256 of "hello\n", a published test vector, and of no bytes.
hello_sha=5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03
empty_sha=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855

new_case
printf 'hello\n' > "$tmp/dist/b-hello.txt"
: > "$tmp/dist/a-empty.txt"
run_summary
check exits_0_for_good_files '[ "$code" -eq 0 ]'
check writes_sha256sums_in_sha256sum_check_format \
  '[ "$sums" = "$empty_sha  a-empty.txt
$hello_sha  b-hello.txt" ]'
check leaves_sha256sums_out_of_its_own_list '! has "SHA256SUMS.txt" "$sums"'
check lists_every_file_in_the_table 'has "a-empty.txt" "$table" && has "b-hello.txt" "$table" && has "SHA256SUMS.txt" "$table"'
check gives_sizes_in_mb_in_the_table 'has "| b-hello.txt | 0.0 MB | 6 |" "$table"'

# A re-run must not checksum the old SHA256SUMS.txt.
run_summary
check replaces_an_old_sha256sums '[ "$(grep -c . "$tmp/dist/SHA256SUMS.txt")" -eq 2 ]'

# Plan §1: the Windows and macOS downloads are at most 40 MB (40,000,000 bytes).
new_case
file_of Switchloft-win-Setup.exe 40000001
file_of Switchloft-1.2.3-macos-universal.dmg 12345678
run_summary
check warns_when_the_windows_installer_is_over_40_mb 'has "::warning" "$out" && has "Switchloft-win-Setup.exe is 40.0 MB" "$out"'
check marks_the_big_installer_in_the_table 'has "| Switchloft-win-Setup.exe | 40.0 MB | 40000001 | over the 40 MB budget |" "$table"'
check does_not_warn_for_a_small_dmg '! has "dmg is" "$out"'
check still_exits_0_with_a_warning '[ "$code" -eq 0 ]'
check shows_a_small_dmg_without_a_mark 'has "| Switchloft-1.2.3-macos-universal.dmg | 12.3 MB | 12345678 |  |" "$table"'

new_case
file_of Switchloft-1.2.3-macos-universal.dmg 41000000
file_of Switchloft-win-Setup.exe 40000000
run_summary
check warns_when_the_macos_dmg_is_over_40_mb 'has "::warning" "$out" && has "Switchloft-1.2.3-macos-universal.dmg is 41.0 MB" "$out"'
check does_not_warn_at_exactly_40_mb '! has "Setup.exe is" "$out"'

# Linux packages and Velopack's full package have no budget (plan §1).
new_case
file_of Switchloft-1.2.3-x86_64.AppImage 60000000
file_of switchloft_1.2.3_amd64.deb 50000000
file_of Switchloft-1.2.3-full.nupkg 45000000
run_summary
check does_not_warn_for_other_packages '! has "::warning" "$out"'

new_case
run_summary
check fails_on_an_empty_folder '[ "$code" -ne 0 ] && has "::error" "$out"'

rm -rf "$tmp/dist"
run_summary
check fails_on_a_missing_folder '[ "$code" -ne 0 ] && has "::error" "$out"'

new_case
mkdir "$tmp/dist/nested"
printf 'x' > "$tmp/dist/x.txt"
run_summary
check fails_on_a_folder_inside '[ "$code" -ne 0 ] && has "::error" "$out" && has "nested" "$out"'

exit $failed
