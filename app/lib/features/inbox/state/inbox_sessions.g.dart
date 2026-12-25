// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'inbox_sessions.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The sessions the inbox has a chip for (spec M3-09, R5): every session
/// of every server, kept up to date by the session events.

@ProviderFor(InboxSessions)
final inboxSessionsProvider = InboxSessionsProvider._();

/// The sessions the inbox has a chip for (spec M3-09, R5): every session
/// of every server, kept up to date by the session events.
final class InboxSessionsProvider
    extends $NotifierProvider<InboxSessions, List<SessionDto>> {
  /// The sessions the inbox has a chip for (spec M3-09, R5): every session
  /// of every server, kept up to date by the session events.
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

String _$inboxSessionsHash() => r'd8d63dcce9a9f888bfe26564c21d7d64241ca26f';

/// The sessions the inbox has a chip for (spec M3-09, R5): every session
/// of every server, kept up to date by the session events.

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
