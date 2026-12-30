// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'thread_clock.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// What the thread tells the day by, for its date separators (spec M3-10,
/// R3). Tests and goldens set a fixed one.

@ProviderFor(threadClock)
final threadClockProvider = ThreadClockProvider._();

/// What the thread tells the day by, for its date separators (spec M3-10,
/// R3). Tests and goldens set a fixed one.

final class ThreadClockProvider
    extends
        $FunctionalProvider<
          DateTime Function(),
          DateTime Function(),
          DateTime Function()
        >
    with $Provider<DateTime Function()> {
  /// What the thread tells the day by, for its date separators (spec M3-10,
  /// R3). Tests and goldens set a fixed one.
  ThreadClockProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'threadClockProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$threadClockHash();

  @$internal
  @override
  $ProviderElement<DateTime Function()> $createElement(
    $ProviderPointer pointer,
  ) => $ProviderElement(pointer);

  @override
  DateTime Function() create(Ref ref) {
    return threadClock(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(DateTime Function() value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<DateTime Function()>(value),
    );
  }
}

String _$threadClockHash() => r'7bc86aa58425afa1a68385af6735307e5b6690bb';
