// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'read_marker.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// Marks the open chat read while the user can read it (spec M3-18, R2,
/// R3): while its thread shows in a visible window that has the focus, #82's
/// focus signal. The thread area keeps one for its chat.
///
/// It calls the core's `markRead` when the chat has unread messages as it
/// comes into view, and again for each batch of new messages from the other
/// side while it is in view. Whatever comes while the window is blurred or
/// hidden, or before the thread shows, is marked read once it is in view
/// again. The core resets the counts at once, and tells WhatsApp at most once
/// in 5 s, as the user's setting allows.
///
/// A call that fails is logged by its type only, and the next new message
/// tries again.

@ProviderFor(ReadMarker)
final readMarkerProvider = ReadMarkerFamily._();

/// Marks the open chat read while the user can read it (spec M3-18, R2,
/// R3): while its thread shows in a visible window that has the focus, #82's
/// focus signal. The thread area keeps one for its chat.
///
/// It calls the core's `markRead` when the chat has unread messages as it
/// comes into view, and again for each batch of new messages from the other
/// side while it is in view. Whatever comes while the window is blurred or
/// hidden, or before the thread shows, is marked read once it is in view
/// again. The core resets the counts at once, and tells WhatsApp at most once
/// in 5 s, as the user's setting allows.
///
/// A call that fails is logged by its type only, and the next new message
/// tries again.
final class ReadMarkerProvider extends $NotifierProvider<ReadMarker, void> {
  /// Marks the open chat read while the user can read it (spec M3-18, R2,
  /// R3): while its thread shows in a visible window that has the focus, #82's
  /// focus signal. The thread area keeps one for its chat.
  ///
  /// It calls the core's `markRead` when the chat has unread messages as it
  /// comes into view, and again for each batch of new messages from the other
  /// side while it is in view. Whatever comes while the window is blurred or
  /// hidden, or before the thread shows, is marked read once it is in view
  /// again. The core resets the counts at once, and tells WhatsApp at most once
  /// in 5 s, as the user's setting allows.
  ///
  /// A call that fails is logged by its type only, and the next new message
  /// tries again.
  ReadMarkerProvider._({
    required ReadMarkerFamily super.from,
    required ChatRef super.argument,
  }) : super(
         retry: null,
         name: r'readMarkerProvider',
         isAutoDispose: true,
         dependencies: null,
         $allTransitiveDependencies: null,
       );

  @override
  String debugGetCreateSourceHash() => _$readMarkerHash();

  @override
  String toString() {
    return r'readMarkerProvider'
        ''
        '($argument)';
  }

  @$internal
  @override
  ReadMarker create() => ReadMarker();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(void value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<void>(value),
    );
  }

  @override
  bool operator ==(Object other) {
    return other is ReadMarkerProvider && other.argument == argument;
  }

  @override
  int get hashCode {
    return argument.hashCode;
  }
}

String _$readMarkerHash() => r'6289d722980da574a080a1d3fd191d11cd3b5330';

/// Marks the open chat read while the user can read it (spec M3-18, R2,
/// R3): while its thread shows in a visible window that has the focus, #82's
/// focus signal. The thread area keeps one for its chat.
///
/// It calls the core's `markRead` when the chat has unread messages as it
/// comes into view, and again for each batch of new messages from the other
/// side while it is in view. Whatever comes while the window is blurred or
/// hidden, or before the thread shows, is marked read once it is in view
/// again. The core resets the counts at once, and tells WhatsApp at most once
/// in 5 s, as the user's setting allows.
///
/// A call that fails is logged by its type only, and the next new message
/// tries again.

final class ReadMarkerFamily extends $Family
    with $ClassFamilyOverride<ReadMarker, void, void, void, ChatRef> {
  ReadMarkerFamily._()
    : super(
        retry: null,
        name: r'readMarkerProvider',
        dependencies: null,
        $allTransitiveDependencies: null,
        isAutoDispose: true,
      );

  /// Marks the open chat read while the user can read it (spec M3-18, R2,
  /// R3): while its thread shows in a visible window that has the focus, #82's
  /// focus signal. The thread area keeps one for its chat.
  ///
  /// It calls the core's `markRead` when the chat has unread messages as it
  /// comes into view, and again for each batch of new messages from the other
  /// side while it is in view. Whatever comes while the window is blurred or
  /// hidden, or before the thread shows, is marked read once it is in view
  /// again. The core resets the counts at once, and tells WhatsApp at most once
  /// in 5 s, as the user's setting allows.
  ///
  /// A call that fails is logged by its type only, and the next new message
  /// tries again.

  ReadMarkerProvider call(ChatRef chat) =>
      ReadMarkerProvider._(argument: chat, from: this);

  @override
  String toString() => r'readMarkerProvider';
}

/// Marks the open chat read while the user can read it (spec M3-18, R2,
/// R3): while its thread shows in a visible window that has the focus, #82's
/// focus signal. The thread area keeps one for its chat.
///
/// It calls the core's `markRead` when the chat has unread messages as it
/// comes into view, and again for each batch of new messages from the other
/// side while it is in view. Whatever comes while the window is blurred or
/// hidden, or before the thread shows, is marked read once it is in view
/// again. The core resets the counts at once, and tells WhatsApp at most once
/// in 5 s, as the user's setting allows.
///
/// A call that fails is logged by its type only, and the next new message
/// tries again.

abstract class _$ReadMarker extends $Notifier<void> {
  late final _$args = ref.$arg as ChatRef;
  ChatRef get chat => _$args;

  void build(ChatRef chat);
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<void, void>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<void, void>,
              void,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, () => build(_$args));
  }
}
