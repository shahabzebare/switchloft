import 'dart:io';

import 'package:switchloft/core/bridge/core_api.dart';

/// Empty folders for the real core, under the system's temporary folder.
///
/// **This keeps the tests away from the keychain.** The core opens it for the
/// first key it needs, and a new database has no server, so no key. A test
/// that uses this must never add a server that answers.
Future<InitConfig> temporaryConfig() async {
  final root = await Directory.systemTemp.createTemp('switchloft-test-');
  return InitConfig(
    appDataDir: '${root.path}/data',
    cacheDir: '${root.path}/cache',
    logsDir: '${root.path}/logs',
    locale: 'en',
    platform: Platform.operatingSystem,
  );
}
