// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'window_activity.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The app's [WindowActivity], on the core it talks to.

@ProviderFor(windowActivity)
final windowActivityProvider = WindowActivityProvider._();

/// The app's [WindowActivity], on the core it talks to.

final class WindowActivityProvider
    extends $FunctionalProvider<WindowActivity, WindowActivity, WindowActivity>
    with $Provider<WindowActivity> {
  /// The app's [WindowActivity], on the core it talks to.
  WindowActivityProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'windowActivityProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$windowActivityHash();

  @$internal
  @override
  $ProviderElement<WindowActivity> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  WindowActivity create(Ref ref) {
    return windowActivity(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(WindowActivity value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<WindowActivity>(value),
    );
  }
}

String _$windowActivityHash() => r'b1ecf748a3c300108ba53a4bc74483f05207481f';
