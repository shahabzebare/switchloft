// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'inbox_clock.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// What the inbox tells the time by, for its rows' times (spec M3-09, R9).
/// Tests and goldens set a fixed one.

@ProviderFor(inboxClock)
final inboxClockProvider = InboxClockProvider._();

/// What the inbox tells the time by, for its rows' times (spec M3-09, R9).
/// Tests and goldens set a fixed one.

final class InboxClockProvider
    extends
        $FunctionalProvider<
          DateTime Function(),
          DateTime Function(),
          DateTime Function()
        >
    with $Provider<DateTime Function()> {
  /// What the inbox tells the time by, for its rows' times (spec M3-09, R9).
  /// Tests and goldens set a fixed one.
  InboxClockProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'inboxClockProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$inboxClockHash();

  @$internal
  @override
  $ProviderElement<DateTime Function()> $createElement(
    $ProviderPointer pointer,
  ) => $ProviderElement(pointer);

  @override
  DateTime Function() create(Ref ref) {
    return inboxClock(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(DateTime Function() value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<DateTime Function()>(value),
    );
  }
}

String _$inboxClockHash() => r'1ddb5fcda81dfacb6e3df6624ece1f5b0d11aa11';
