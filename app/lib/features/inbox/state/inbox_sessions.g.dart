// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'inbox_sessions.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The sessions the inbox has a chip for (spec M3-09, R5): every session
/// of every server, in the core's order, kept up to date by the session
/// events. None when they can't be listed: the chips are a filter, and
/// the list still works without them.

@ProviderFor(InboxSessions)
final inboxSessionsProvider = InboxSessionsProvider._();

/// The sessions the inbox has a chip for (spec M3-09, R5): every session
/// of every server, in the core's order, kept up to date by the session
/// events. None when they can't be listed: the chips are a filter, and
/// the list still works without them.
final class InboxSessionsProvider
    extends $NotifierProvider<InboxSessions, List<SessionDto>> {
  /// The sessions the inbox has a chip for (spec M3-09, R5): every session
  /// of every server, in the core's order, kept up to date by the session
  /// events. None when they can't be listed: the chips are a filter, and
  /// the list still works without them.
  InboxSessionsProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'inboxSessionsProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$inboxSessionsHash();

  @$internal
  @override
  InboxSessions create() => InboxSessions();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(List<SessionDto> value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<List<SessionDto>>(value),
    );
  }
}

String _$inboxSessionsHash() => r'c3e44a788fddffd3c3f10f3ad7357b66bb48d63e';

/// The sessions the inbox has a chip for (spec M3-09, R5): every session
/// of every server, in the core's order, kept up to date by the session
/// events. None when they can't be listed: the chips are a filter, and
/// the list still works without them.

abstract class _$InboxSessions extends $Notifier<List<SessionDto>> {
  List<SessionDto> build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<List<SessionDto>, List<SessionDto>>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<List<SessionDto>, List<SessionDto>>,
              List<SessionDto>,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}
