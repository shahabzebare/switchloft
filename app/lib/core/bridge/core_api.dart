/// The Rust core as Dart sees it (spec M1-16, R8; plan §4.10).
///
/// Everything in the app talks to a [CoreApi]. The app uses [RustCoreApi];
/// tests use `FakeCoreApi`, so they need no Rust library.
library;

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import '../../src/rust/api/avatars.dart' as rust;
import '../../src/rust/api/caps.dart' as rust;
import '../../src/rust/api/inbox.dart' as rust;
import '../../src/rust/api/lifecycle.dart' as rust;
import '../../src/rust/api/servers.dart' as rust;
import '../../src/rust/api/sessions.dart' as rust;
import '../../src/rust/api/settings.dart' as rust;
import '../../src/rust/api/storage.dart' as rust;
import '../../src/rust/api/thread.dart' as rust;
import '../../src/rust/api/window.dart' as rust;
import '../../src/rust/dto.dart';
import '../../src/rust/frb_generated.dart';

export '../../src/rust/dto.dart';

/// What the core can do. Every call throws a [BridgeError] when it fails.
///
/// Call [init] first. Then listen to [uiEvents], and only after that ask for
/// the lists: a change in between comes as an event. An event that comes
/// before the list is newer than it, so keep the event's version of that
/// thing.
abstract class CoreApi {
  /// Starts the core. Calling it again, as a hot restart does, starts nothing
  /// and returns the same [AppInfo].
  Future<AppInfo> init(InitConfig config);

  /// Everything that changes, in batches. A new call ends the stream before.
  ///
  /// What goes wrong comes as a [UiEvent_Error]. Call it after [init]:
  /// [RustCoreApi] throws a [StateError] if [init] was never called, and
  /// until [init] has succeeded its stream gets only
  /// [ErrorCode.notInitialized], then ends. `FakeCoreApi` needs no [init].
  Stream<UiEventBatch> uiEvents();

  /// Says whether the window is on screen, and which chat the user looks at.
  /// A hidden window gets fewer batches.
  Future<void> setWindowState({required bool visible, ChatRef? focusedChat});

  /// Says that the window got ([focused] true) or lost the keyboard focus,
  /// for the presence policy (spec M3-19, R1).
  Future<void> setWindowFocus(bool focused);

  /// Says that the user typed, clicked or scrolled in the window, for the
  /// presence policy (spec M3-19, R1). Call it at most once every 5 s.
  Future<void> noteUserInput();

  /// Adds a server. Its steps come as [UiEvent_ProbeProgress].
  Future<ServerDto> addServer(AddServerInput input);

  /// Changes a server's name, URL or key.
  Future<ServerDto> updateServer(String id, ServerPatchInput patch);

  /// Removes a server. No event says that it is gone: drop it when this
  /// returns.
  Future<void> removeServer(String id);

  /// Every server, oldest first.
  Future<List<ServerDto>> listServers();

  /// The sessions of one server, or of all of them.
  Future<List<SessionDto>> listSessions({String? serverId});

  /// What can be done with a session.
  Future<CapsDto> capabilities(SessionRef session);

  /// One page of the inbox, newest first, as the core stores it (spec
  /// M3-08). Ask for the next page with [ChatPage.next].
  Future<ChatPage> inbox(InboxQuery query);

  /// The rows of [chats] that [inbox] lists for [query], on any of its
  /// pages, in its order (spec M3-09, R11). A chat it doesn't list, or that
  /// is gone, is left out. At most 200 chats a call.
  Future<List<ChatRowDto>> chatRows(InboxQuery query, List<ChatRef> chats);

  /// One page of [chat]'s messages, oldest first (spec M3-08, R3): older or
  /// newer than [cursor], from [MessagePage.older] or [MessagePage.newer].
  /// Without a cursor, [Direction.older] is the newest page. [limit] is 1 to
  /// 500. An older page can come back empty short of the chat's start: page
  /// back from its `older` again.
  Future<MessagePage> messages(
    ChatRef chat, {
    Cursor? cursor,
    required Direction dir,
    required int limit,
  });

  /// [msg] and up to [radius] stored messages on each side of it, oldest
  /// first, with cursors both ways (spec M3-08, R4). Throws
  /// [ErrorCode.notCached] when the chat has no such stored message.
  Future<MessagePage> messagesAround(
    ChatRef chat,
    MsgRef msg, {
    required int radius,
  });

  /// [chat]'s first message sent at or after [ts], in Unix seconds, or null
  /// when none is that new (spec M3-08, R5). It may page the chat's history
  /// back from the server first. Throws [ErrorCode.cancelled] when a newer
  /// call for the same chat took over.
  Future<MsgRef?> messageAtOrAfter(ChatRef chat, int ts);

  /// The messages of [pks] stored in [chat], as [messages] returns them, in
  /// the chat's order, each once (spec M3-10, R10). A row id of another chat,
  /// or of no message, is left out. At most 200 row ids a call.
  Future<List<MessageDto>> messageRows(ChatRef chat, List<int> pks);

  /// Marks [chat] read: its unread counts go to 0 (spec M3-18, R2, R3). Call
  /// it while its thread shows in a focused window, when it has unread
  /// messages and again as new ones come. The core tells WhatsApp, at most
  /// once in 5 s, when the user's read receipts setting is on.
  Future<void> markRead(ChatRef chat);

  /// "Mark as read on phone" (spec M3-18, R4): WhatsApp hears that [chat]
  /// was read now, whatever the read receipts setting says. False when it
  /// can't: the session isn't working.
  Future<bool> markReadOnPhone(ChatRef chat);

  /// Every setting that was stored.
  Future<List<SettingDto>> getSettings();

  /// Fetches, in the background, the avatars of [chats], what the lists
  /// show once scrolling has stopped (spec M3-17, R1, R2). Each call
  /// replaces the one before: when two lists show at once, pass the rows of
  /// both. Each chat whose picture changed comes as a `ChatChanged`. Throws
  /// `InvalidInput` for a chat that isn't one.
  Future<void> ensureAvatars(List<ChatRef> chats);

  /// Asks for [chat]'s new picture, when the user asks for it (spec M3-17,
  /// R7). Throws a [BridgeError] with [ErrorCode.cooldown] and
  /// `retryAfterSecs` within 10 minutes of the chat's last refresh.
  Future<void> refreshAvatar(ChatRef chat);

  /// Stores a setting. [valueJson] is JSON text. A lower
  /// `storage.media_cache_max_bytes` evicts down to it before this returns
  /// (spec M3-13, R4).
  Future<void> setSetting(String key, String valueJson);

  /// How much disk Switchloft uses: the media cache against its limit, and
  /// the database (spec M3-13, R1).
  Future<StorageUsageDto> storageUsage();

  /// Deletes every file of the media cache; messages and settings stay
  /// (spec M3-13, R6). Files the OS won't delete now stay, and are counted
  /// (R7).
  Future<ClearResultDto> clearMediaCache();
}

/// The real core, in the Rust library that ships with the app.
class RustCoreApi implements CoreApi {
  /// [init] loads the library, so nothing else works before it.
  const RustCoreApi();

  @override
  Future<AppInfo> init(InitConfig config) async {
    // A hot restart starts a new isolate, which has to load it again.
    if (!RustLib.instance.initialized) await RustLib.init();
    return rust.init(cfg: config);
  }

  @override
  Stream<UiEventBatch> uiEvents() => rust.uiEvents();

  @override
  Future<void> setWindowState({required bool visible, ChatRef? focusedChat}) =>
      rust.setWindowState(visible: visible, focusedChat: focusedChat);

  // These two are synchronous in the core, so they reach it in the order
  // they are made: a blur and the focus right after it never swap (spec
  // M3-19, R1). The call is made before this returns; an error comes as
  // the returned future's.
  @override
  Future<void> setWindowFocus(bool focused) async {
    rust.setWindowFocus(focused: focused);
  }

  @override
  Future<void> noteUserInput() async {
    rust.noteUserInput();
  }

  @override
  Future<ServerDto> addServer(AddServerInput input) =>
      rust.addServer(input: input);

  @override
  Future<ServerDto> updateServer(String id, ServerPatchInput patch) =>
      rust.updateServer(id: id, patch: patch);

  @override
  Future<void> removeServer(String id) => rust.removeServer(id: id);

  @override
  Future<List<ServerDto>> listServers() => rust.listServers();

  @override
  Future<List<SessionDto>> listSessions({String? serverId}) =>
      rust.listSessions(filter: SessionFilter(serverId: serverId));

  @override
  Future<CapsDto> capabilities(SessionRef session) =>
      rust.capabilities(s: session);

  @override
  Future<ChatPage> inbox(InboxQuery query) => rust.inbox(q: query);

  @override
  Future<List<ChatRowDto>> chatRows(InboxQuery query, List<ChatRef> chats) =>
      rust.chatRows(q: query, chats: chats);

  @override
  Future<MessagePage> messages(
    ChatRef chat, {
    Cursor? cursor,
    required Direction dir,
    required int limit,
  }) => rust.messages(chat: chat, cursor: cursor, dir: dir, limit: limit);

  @override
  Future<MessagePage> messagesAround(
    ChatRef chat,
    MsgRef msg, {
    required int radius,
  }) => rust.messagesAround(chat: chat, msg: msg, radius: radius);

  @override
  Future<MsgRef?> messageAtOrAfter(ChatRef chat, int ts) =>
      rust.messageAtOrAfter(chat: chat, ts: ts);

  @override
  Future<List<MessageDto>> messageRows(ChatRef chat, List<int> pks) =>
      rust.messageRows(chat: chat, pks: Int64List.fromList(pks));

  @override
  Future<void> markRead(ChatRef chat) => rust.markRead(chat: chat);

  @override
  Future<bool> markReadOnPhone(ChatRef chat) =>
      rust.markReadOnPhone(chat: chat);

  @override
  Future<List<SettingDto>> getSettings() => rust.getSettings();

  @override
  Future<void> setSetting(String key, String valueJson) =>
      rust.setSetting(key: key, valueJson: valueJson);

  @override
  Future<void> ensureAvatars(List<ChatRef> chats) =>
      rust.ensureAvatars(chats: chats);

  @override
  Future<void> refreshAvatar(ChatRef chat) => rust.refreshAvatar(chat: chat);

  @override
  Future<StorageUsageDto> storageUsage() => rust.storageUsage();

  @override
  Future<ClearResultDto> clearMediaCache() => rust.clearMediaCache();
}
