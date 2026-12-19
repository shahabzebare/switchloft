import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/app_folders.dart';
import 'package:switchloft/core/bridge/core_api.dart';

void main() {
  List<String> folders(String os, Map<String, String> environment) {
    final config = initConfigFor(
      os: os,
      environment: environment,
      locale: 'ar',
    );
    expect(config.platform, os);
    expect(config.locale, 'ar');
    return [config.appDataDir, config.cacheDir, config.logsDir];
  }

  test('macOS uses the Library folders', () {
    expect(folders('macos', {'HOME': '/Users/me'}), [
      '/Users/me/Library/Application Support/app.switchloft.Switchloft',
      '/Users/me/Library/Caches/app.switchloft.Switchloft',
      '/Users/me/Library/Logs/app.switchloft.Switchloft',
    ]);
  });

  test('Windows keeps the data on this computer', () {
    const local = r'C:\Users\me\AppData\Local';
    expect(
      folders('windows', {
        'LOCALAPPDATA': local,
        'APPDATA': r'C:\Users\me\AppData\Roaming',
      }),
      [
        '$local\\app.switchloft.Switchloft\\data',
        '$local\\app.switchloft.Switchloft\\cache',
        '$local\\app.switchloft.Switchloft\\logs',
      ],
    );
  });

  test('Linux uses the XDG folders, or their defaults', () {
    expect(folders('linux', {'HOME': '/home/me'}), [
      '/home/me/.local/share/app.switchloft.Switchloft',
      '/home/me/.cache/app.switchloft.Switchloft',
      '/home/me/.local/state/app.switchloft.Switchloft',
    ]);
    expect(
      folders('linux', {
        'HOME': '/home/me',
        'XDG_DATA_HOME': '/data',
        // A relative path is invalid by the XDG rules, and an empty one is
        // none.
        'XDG_CACHE_HOME': 'cache',
        'XDG_STATE_HOME': '',
      }),
      [
        '/data/app.switchloft.Switchloft',
        '/home/me/.cache/app.switchloft.Switchloft',
        '/home/me/.local/state/app.switchloft.Switchloft',
      ],
    );
  });

  test('says so when the OS names no folder', () {
    for (final os in ['macos', 'windows', 'linux']) {
      expect(
        () => folders(os, const {}),
        throwsA(
          isA<BridgeError>().having(
            (error) => error.code,
            'code',
            ErrorCode.internal,
          ),
        ),
        reason: os,
      );
    }
  });
}
