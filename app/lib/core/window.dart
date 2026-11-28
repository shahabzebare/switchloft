import 'dart:ui' show Size;

import 'package:window_manager/window_manager.dart';

/// Size of a new window (spec P0-04, R8).
const Size kDefaultWindowSize = Size(1280, 800);

/// The window can't be resized below this (spec P0-04, R8).
const Size kMinimumWindowSize = Size(960, 600);

/// Window title on every OS.
const String kWindowTitle = 'Switchloft';

/// Sets up the native window: title, size, minimum size and position, then
/// shows it. Call once from `main`, after `WidgetsFlutterBinding.ensureInitialized()`.
///
/// Uses the window_manager 0.7 API (built on nativeapi), which is synchronous.
/// Does nothing when there is no native window, for example in widget tests.
void initWindow() {
  final window = WindowManager.instance.getCurrent();
  if (window == null) return;
  window.title = kWindowTitle;
  window.setSize(kDefaultWindowSize.toNative(), false);
  window.minimumSize = kMinimumWindowSize.toNative();
  window.center();
  window.show();
}
