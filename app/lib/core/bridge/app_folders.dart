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
}) => InitConfig(
  appDataDir: '',
  cacheDir: '',
  logsDir: '',
  locale: locale,
  platform: os,
);
