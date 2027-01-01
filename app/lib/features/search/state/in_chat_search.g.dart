// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'in_chat_search.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// A thread's search (`inChatSearchProvider(chat)`; spec M3-21, R6): what
/// was typed, searched in the chat 250 ms after the last change, and which
/// hit shows. The newest hit shows first; next goes to an older hit,
/// previous to a newer one, each a jump of the thread to its message,
/// highlighted (`jumpToMessage`, through `messages_around`). Past the hits
/// loaded, next loads the search's next page. What fails is logged by its
/// type only.

@ProviderFor(InChatSearch)
final inChatSearchProvider = InChatSearchFamily._();

/// A thread's search (`inChatSearchProvider(chat)`; spec M3-21, R6): what
/// was typed, searched in the chat 250 ms after the last change, and which
/// hit shows. The newest hit shows first; next goes to an older hit,
/// previous to a newer one, each a jump of the thread to its message,
/// highlighted (`jumpToMessage`, through `messages_around`). Past the hits
/// loaded, next loads the search's next page. What fails is logged by its
/// type only.
final class InChatSearchProvider
    extends $NotifierProvider<InChatSearch, InChatSearchState> {
  /// A thread's search (`inChatSearchProvider(chat)`; spec M3-21, R6): what
  /// was typed, searched in the chat 250 ms after the last change, and which
  /// hit shows. The newest hit shows first; next goes to an older hit,
  /// previous to a newer one, each a jump of the thread to its message,
  /// highlighted (`jumpToMessage`, through `messages_around`). Past the hits
  /// loaded, next loads the search's next page. What fails is logged by its
  /// type only.
  InChatSearchProvider._({
    required InChatSearchFamily super.from,
    required ChatRef super.argument,
  }) : super(
         retry: null,
         name: r'inChatSearchProvider',
         isAutoDispose: true,
         dependencies: null,
         $allTransitiveDependencies: null,
       );

  @override
  String debugGetCreateSourceHash() => _$inChatSearchHash();

  @override
  String toString() {
    return r'inChatSearchProvider'
        ''
        '($argument)';
  }

  @$internal
  @override
  InChatSearch create() => InChatSearch();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(InChatSearchState value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<InChatSearchState>(value),
    );
  }

  @override
  bool operator ==(Object other) {
    return other is InChatSearchProvider && other.argument == argument;
  }

  @override
  int get hashCode {
    return argument.hashCode;
  }
}

String _$inChatSearchHash() => r'125208dc60e4e1080839a34bc27df7187994379b';

/// A thread's search (`inChatSearchProvider(chat)`; spec M3-21, R6): what
/// was typed, searched in the chat 250 ms after the last change, and which
/// hit shows. The newest hit shows first; next goes to an older hit,
/// previous to a newer one, each a jump of the thread to its message,
/// highlighted (`jumpToMessage`, through `messages_around`). Past the hits
/// loaded, next loads the search's next page. What fails is logged by its
/// type only.

final class InChatSearchFamily extends $Family
    with
        $ClassFamilyOverride<
          InChatSearch,
          InChatSearchState,
          InChatSearchState,
          InChatSearchState,
          ChatRef
        > {
  InChatSearchFamily._()
    : super(
        retry: null,
        name: r'inChatSearchProvider',
        dependencies: null,
        $allTransitiveDependencies: null,
        isAutoDispose: true,
      );

  /// A thread's search (`inChatSearchProvider(chat)`; spec M3-21, R6): what
  /// was typed, searched in the chat 250 ms after the last change, and which
  /// hit shows. The newest hit shows first; next goes to an older hit,
  /// previous to a newer one, each a jump of the thread to its message,
  /// highlighted (`jumpToMessage`, through `messages_around`). Past the hits
  /// loaded, next loads the search's next page. What fails is logged by its
  /// type only.

  InChatSearchProvider call(ChatRef chat) =>
      InChatSearchProvider._(argument: chat, from: this);

  @override
  String toString() => r'inChatSearchProvider';
}

/// A thread's search (`inChatSearchProvider(chat)`; spec M3-21, R6): what
/// was typed, searched in the chat 250 ms after the last change, and which
/// hit shows. The newest hit shows first; next goes to an older hit,
/// previous to a newer one, each a jump of the thread to its message,
/// highlighted (`jumpToMessage`, through `messages_around`). Past the hits
/// loaded, next loads the search's next page. What fails is logged by its
/// type only.

abstract class _$InChatSearch extends $Notifier<InChatSearchState> {
  late final _$args = ref.$arg as ChatRef;
  ChatRef get chat => _$args;

  InChatSearchState build(ChatRef chat);
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<InChatSearchState, InChatSearchState>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<InChatSearchState, InChatSearchState>,
              InChatSearchState,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, () => build(_$args));
  }
}
