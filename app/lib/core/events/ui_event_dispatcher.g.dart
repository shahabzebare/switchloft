// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'ui_event_dispatcher.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The app's one [UiEventDispatcher], on the core's stream. When the core
/// didn't start, nothing is asked of it, so it gets no events.

@ProviderFor(uiEventDispatcher)
final uiEventDispatcherProvider = UiEventDispatcherProvider._();

/// The app's one [UiEventDispatcher], on the core's stream. When the core
/// didn't start, nothing is asked of it, so it gets no events.

final class UiEventDispatcherProvider
    extends
        $FunctionalProvider<
          UiEventDispatcher,
          UiEventDispatcher,
          UiEventDispatcher
        >
    with $Provider<UiEventDispatcher> {
  /// The app's one [UiEventDispatcher], on the core's stream. When the core
  /// didn't start, nothing is asked of it, so it gets no events.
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

String _$uiEventDispatcherHash() => r'b82a688f6fcbe92b58e37700ce5b1e2019c57249';
