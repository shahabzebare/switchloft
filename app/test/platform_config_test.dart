// Checks the per-OS project files that `flutter create` generates, so the app
// id, names, entitlements, minimum OS and bundled fonts can't drift silently.
// Runs from the app/ directory (flutter test's working directory).
import 'dart:io';

import 'dart:ui' show Size;

import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/window.dart';

String read(String path) => File(path).readAsStringSync();

bool sameBytes(String a, String b) {
  final x = File(a).readAsBytesSync();
  final y = File(b).readAsBytesSync();
  if (x.length != y.length) return false;
  for (var i = 0; i < x.length; i++) {
    if (x[i] != y[i]) return false;
  }
  return true;
}

void main() {
  test('only the three desktop platforms exist (R1)', () {
    for (final dir in ['macos', 'windows', 'linux']) {
      expect(Directory(dir).existsSync(), isTrue, reason: dir);
    }
    for (final dir in ['android', 'ios', 'web']) {
      expect(Directory(dir).existsSync(), isFalse, reason: dir);
    }
  });

  test('macOS bundle id and product name (R2, R3)', () {
    final info = read('macos/Runner/Configs/AppInfo.xcconfig');
    expect(
      info,
      contains('PRODUCT_BUNDLE_IDENTIFIER = app.switchloft.Switchloft\n'),
    );
    expect(info, contains('PRODUCT_NAME = Switchloft\n'));
  });

  test('Linux application id and window title (R2, R3)', () {
    expect(
      read('linux/CMakeLists.txt'),
      contains('set(APPLICATION_ID "app.switchloft.Switchloft")'),
    );
    final runner = read('linux/runner/my_application.cc');
    expect(runner, contains('gtk_window_set_title(window, "Switchloft")'));
    expect(runner, contains('gtk_window_set_icon_from_file'));
  });

  test('Windows resources and window title name Switchloft (R2, R3)', () {
    final rc = read('windows/runner/Runner.rc');
    for (final key in ['CompanyName', 'FileDescription', 'ProductName']) {
      expect(rc, contains('VALUE "$key", "Switchloft"'), reason: key);
    }
    expect(read('windows/runner/main.cpp'), contains('L"Switchloft"'));
  });

  test('macOS apps may reach WAHA servers (R10)', () {
    for (final f in ['DebugProfile', 'Release']) {
      expect(
        read('macos/Runner/$f.entitlements'),
        contains('<key>com.apple.security.network.client</key>'),
        reason: f,
      );
    }
  });

  test('macOS deployment target is 12.0 everywhere (R7)', () {
    final targets = RegExp(r'MACOSX_DEPLOYMENT_TARGET = ([0-9.]+);')
        .allMatches(read('macos/Runner.xcodeproj/project.pbxproj'))
        .map((m) => m.group(1))
        .toSet();
    expect(targets, {'12.0'});
  });

  test('each font family is bundled with its OFL license (R5)', () {
    final pubspec = read('pubspec.yaml');
    for (final family in [
      'Inter',
      'NotoSansArabic',
      'JetBrainsMono',
      'BricolageGrotesque',
    ]) {
      expect(pubspec, contains('- family: $family'), reason: family);
      final dir = Directory('assets/fonts/$family');
      expect(File('${dir.path}/OFL.txt').existsSync(), isTrue, reason: family);
      expect(
        dir.listSync().where((f) => f.path.endsWith('.ttf')),
        isNotEmpty,
        reason: family,
      );
    }
  });

  test('native runners open at kDefaultWindowSize (R8)', () {
    final linux = RegExp(r'gtk_window_set_default_size\(window, (\d+), (\d+)\)')
        .firstMatch(read('linux/runner/my_application.cc'));
    final windows = RegExp(r'Win32Window::Size size\((\d+), (\d+)\)')
        .firstMatch(read('windows/runner/main.cpp'));
    for (final match in [linux, windows]) {
      expect(match, isNotNull);
      final size = Size(
        double.parse(match!.group(1)!),
        double.parse(match.group(2)!),
      );
      expect(size, kDefaultWindowSize);
    }
  });

  test('every icon in the macOS asset catalog exists (R4)', () {
    const dir = 'macos/Runner/Assets.xcassets/AppIcon.appiconset';
    final files = RegExp(r'"filename" : "([^"]+)"')
        .allMatches(read('$dir/Contents.json'))
        .map((m) => m.group(1)!)
        .toSet();
    expect(files, isNotEmpty);
    for (final file in files) {
      expect(File('$dir/$file').existsSync(), isTrue, reason: file);
    }
  });

  test('Windows and Linux use the brand icons, and Linux installs it (R4)', () {
    expect(
      sameBytes(
        'windows/runner/resources/app_icon.ico',
        '../brand/icon/switchloft.ico',
      ),
      isTrue,
    );
    expect(
      sameBytes(
        'linux/runner/resources/app_icon.png',
        '../brand/icon/png/switchloft-256.png',
      ),
      isTrue,
    );
    expect(
      read('linux/CMakeLists.txt'),
      contains('runner/resources/app_icon.png'),
    );
  });
}
