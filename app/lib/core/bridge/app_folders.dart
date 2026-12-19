import 'dart:io' show Platform;

import 'core_api.dart';

/// The app's folder name, the same as its bundle and application id. On
/// Windows it also keeps the data out of the folder of the installer.
const String kAppFolder = 'app.switchloft.Switchloft';

/// What the app starts the core with on this computer.
///
/// Throws a [BridgeError] when the OS doesn't say where the user's files are.
InitConfig initConfigOfThisComputer() => initConfigFor(
  os: Platform.operatingSystem,
  environment: Platform.environment,
  locale: Platform.localeName,
);

/// The folders for [os], by the rules of that OS:
///
/// - macOS: `~/Library/Application Support`, `Caches` and `Logs`. In the
///   sandbox, `HOME` is the app's container.
/// - Windows: below `%LOCALAPPDATA%`, not `%APPDATA%`: that one can be copied
///   to a company server, and the messages must stay on this computer.
/// - Linux: the XDG folders.
InitConfig initConfigFor({
  required String os,
  required Map<String, String> environment,
  required String locale,
}) {
  final windows = os == 'windows';
  // Windows paths use a backslash, also in a test on another OS.
  String join(String folder, List<String> parts) =>
      [folder, ...parts].join(windows ? r'\' : '/');

  // Only an absolute path counts. The XDG rules say so, and a relative one
  // would depend on where the app was started from.
  String? folder(String name) {
    final value = environment[name] ?? '';
    final isAbsolute = windows
        ? RegExp(r'^([A-Za-z]:)?\\').hasMatch(value)
        : value.startsWith('/');
    return isAbsolute ? value : null;
  }

  String required(String name) =>
      folder(name) ??
      (throw BridgeError(
        code: ErrorCode.internal,
        message: 'the system sets no folder for $name',
      ));

  String below(String? xdg, List<String> fallback) =>
      join(xdg ?? join(required('HOME'), fallback), [kAppFolder]);

  final (data, cache, logs) = switch (os) {
    'windows' => (
      join(required('LOCALAPPDATA'), [kAppFolder, 'data']),
      join(required('LOCALAPPDATA'), [kAppFolder, 'cache']),
      join(required('LOCALAPPDATA'), [kAppFolder, 'logs']),
    ),
    'macos' => (
      below(null, ['Library', 'Application Support']),
      below(null, ['Library', 'Caches']),
      below(null, ['Library', 'Logs']),
    ),
    _ => (
      below(folder('XDG_DATA_HOME'), ['.local', 'share']),
      below(folder('XDG_CACHE_HOME'), ['.cache']),
      below(folder('XDG_STATE_HOME'), ['.local', 'state']),
    ),
  };
  return InitConfig(
    appDataDir: data,
    cacheDir: cache,
    logsDir: logs,
    locale: locale,
    platform: os,
  );
}
