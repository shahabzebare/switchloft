import 'dart:ui' show Size;

import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/window.dart';

void main() {
  test('default window size is 1280 x 800 (R8)', () {
    expect(kDefaultWindowSize, const Size(1280, 800));
  });

  test('minimum window size is 960 x 600 and fits the default (R8)', () {
    expect(kMinimumWindowSize, const Size(960, 600));
    expect(
      kMinimumWindowSize.width,
      lessThanOrEqualTo(kDefaultWindowSize.width),
    );
    expect(
      kMinimumWindowSize.height,
      lessThanOrEqualTo(kDefaultWindowSize.height),
    );
  });

  test('window title is Switchloft (R3)', () {
    expect(kWindowTitle, 'Switchloft');
  });
}
