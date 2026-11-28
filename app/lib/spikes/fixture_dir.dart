import 'dart:io';
import 'dart:math' as math;

/// The fixture chat's folder inside `spike-data/`, laid out like
/// `tools/fixtures/` so voice notes resolve to `../../voice/`.
const List<String> _tenk = ['spike-data', 'fixtures', 'generated', 'tenk'];

/// Finds the 10k fixture chat for the thread spike (spec P0-10), or null.
///
/// Tries, in order, and takes the first folder whose `messages.jsonl` can be
/// read:
/// 1. `--dart-define=SPIKE_FIXTURE_DIR=...`. The macOS App Sandbox hides
///    folders outside the app, so this works on Windows and Linux only.
/// 2. `spike-data/fixtures/generated/tenk` next to the executable (the
///    Windows and Linux spike builds, see `spike-builds.yml`).
/// 3. The same folder in the app bundle's `Contents/Resources` (macOS debug
///    and profile builds copy it there at build time).
String? findFixtureDir({
  String define = const String.fromEnvironment('SPIKE_FIXTURE_DIR'),
  String? executable,
  bool Function(String path)? exists,
}) {
  final exe = executable ?? Platform.resolvedExecutable;
  final fileExists = exists ?? _canRead;
  final separator = exe.contains(r'\') && !exe.contains('/') ? r'\' : '/';
  String join(String dir, List<String> parts) =>
      [dir, ...parts].join(separator);
  String parent(String path) =>
      path.substring(0, math.max(0, path.lastIndexOf(separator)));

  final exeDir = parent(exe);
  final candidates = [
    if (define.isNotEmpty) define,
    join(exeDir, _tenk),
    join(parent(exeDir), ['Resources', ..._tenk]),
  ];
  for (final dir in candidates) {
    if (fileExists(join(dir, ['messages.jsonl']))) return dir;
  }
  return null;
}

/// Whether [path] can be opened for reading. Not `existsSync`: the macOS
/// sandbox lets the app see files outside it but not read them.
bool _canRead(String path) {
  try {
    File(path).openSync().closeSync();
    return true;
  } on FileSystemException {
    return false;
  }
}
