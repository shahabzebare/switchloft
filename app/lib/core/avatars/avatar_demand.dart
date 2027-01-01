import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../bridge/core_api.dart';
import '../bridge/core_providers.dart';

part 'avatar_demand.g.dart';

/// A list that shows avatars (spec M3-22, D7).
enum AvatarSource {
  /// The inbox's chat list.
  inbox,

  /// The members of a group's drawer.
  groupMembers,
}

/// Which avatars the lists show now, and the one caller of
/// `CoreApi.ensureAvatars` (spec M3-17, R2; spec M3-22, D7). Each call of
/// it replaces the one before, so each list says what it shows here, and
/// this sends the union of every list's: the inbox's first, each chat
/// once, whenever one of them changes.
///
/// It is no provider state that widgets watch: a list tells it what it
/// shows also as it is disposed, when no provider may change.
class AvatarDemand {
  /// The demand on [core].
  AvatarDemand(this._core);

  final CoreApi _core;
  final Map<AvatarSource, List<ChatRef>> _shown = {};

  /// [source] shows [chats] now: none when it closes.
  void show(AvatarSource source, List<ChatRef> chats) {
    _shown[source] = List.unmodifiable(chats);
    final union = {for (final source in AvatarSource.values) ...?_shown[source]}
        .toList();
    unawaited(
      _core
          .ensureAvatars(union)
          .catchError(
            // Its type only: the text could say anything. The next stop asks
            // again.
            (Object error) => debugPrint(
              'Switchloft: avatars were not asked for: ${error.runtimeType}',
            ),
          ),
    );
  }
}

/// The app's [AvatarDemand], on the core it talks to.
@Riverpod(keepAlive: true)
AvatarDemand avatarDemand(Ref ref) => AvatarDemand(ref.watch(coreApiProvider));
