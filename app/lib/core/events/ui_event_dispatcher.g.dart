// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'ui_event_dispatcher.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The app's one [UiEventDispatcher].

@ProviderFor(uiEventDispatcher)
final uiEventDispatcherProvider = UiEventDispatcherProvider._();

/// The app's one [UiEventDispatcher].

final class UiEventDispatcherProvider
    extends
        $FunctionalProvider<
          UiEventDispatcher,
          UiEventDispatcher,
          UiEventDispatcher
        >
    with $Provider<UiEventDispatcher> {
  /// The app's one [UiEventDispatcher].
  UiEventDispatcherProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'uiEventDispatcherProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$uiEventDispatcherHash();

  @$internal
  @override
  $ProviderElement<UiEventDispatcher> $createElement(
    $ProviderPointer pointer,
  ) => $ProviderElement(pointer);

  @override
  UiEventDispatcher create(Ref ref) {
    return uiEventDispatcher(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(UiEventDispatcher value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<UiEventDispatcher>(value),
    );
  }
}

String _$uiEventDispatcherHash() => r'4c3ee77aab92bb2f9e1e7184c212160fa8f2966a';
