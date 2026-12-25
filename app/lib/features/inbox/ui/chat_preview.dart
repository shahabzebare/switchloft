import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';

/// What an inbox row shows of its last message (spec M3-09, R4): an icon for
/// its kind, if it has one, and its text.
typedef ChatPreviewText = ({IconData? icon, String text});

/// The preview of [preview] in a chat that is a [group] or not: "You: "
/// before what the account sent, the sender's name before others' messages
/// in a group, an icon and the caption or the kind's name for media, and
/// the deleted text for a message deleted for everyone.
///
/// The line is for a paragraph in the UI's direction (R4 with the RTL
/// rules): the sender's name and the message's own text, which can be in
/// any script, are first-strong isolates, so each keeps its own direction
/// and the prefix stays at the line's start. The app's own strings, a
/// kind's name and the deleted texts, need none.
ChatPreviewText chatPreview(
  PreviewDto? preview, {
  required bool group,
  required AppLocalizations l10n,
}) {
  if (preview == null) return (icon: null, text: '');
  final caption = preview.text?.trim();
  final hasCaption = caption != null && caption.isNotEmpty;
  final own = hasCaption ? _isolate(caption) : '';
  final (icon, body) = preview.revoked
      ? (
          Icons.block,
          preview.fromMe ? l10n.previewDeletedByYou : l10n.previewDeleted,
        )
      : switch (preview.kind) {
          MessageKindDto.text => (null, own),
          MessageKindDto.system => (
            Icons.info_outline,
            hasCaption ? own : l10n.previewSystem,
          ),
          MessageKindDto.unknown => (Icons.help_outline, l10n.previewUnknown),
          final kind => (_icons[kind], hasCaption ? own : _name(kind, l10n)),
        };
  if (body.isEmpty) return (icon: icon, text: '');
  if (preview.revoked && preview.fromMe) return (icon: icon, text: body);
  final sender = preview.senderName;
  final text = preview.fromMe
      ? l10n.previewYou(body)
      : group && sender != null && sender.isNotEmpty
      ? l10n.previewSender(_isolate(sender), body)
      : body;
  return (icon: icon, text: text);
}

/// [text] as a first-strong isolate (U+2068 … U+2069): it reads in the
/// direction of its own first strong character, whatever is around it.
String _isolate(String text) => '\u2068$text\u2069';

/// The icon of each kind of media.
const _icons = {
  MessageKindDto.image: Icons.photo_camera_outlined,
  MessageKindDto.video: Icons.videocam_outlined,
  MessageKindDto.voice: Icons.mic_none,
  MessageKindDto.audio: Icons.headphones_outlined,
  MessageKindDto.document: Icons.insert_drive_file_outlined,
  MessageKindDto.sticker: Icons.emoji_emotions_outlined,
  MessageKindDto.location: Icons.location_on_outlined,
  MessageKindDto.vCard: Icons.person_outline,
  MessageKindDto.poll: Icons.poll_outlined,
};

/// The name of a kind of media, for one without a caption.
String _name(MessageKindDto kind, AppLocalizations l10n) => switch (kind) {
  MessageKindDto.image => l10n.previewPhoto,
  MessageKindDto.video => l10n.previewVideo,
  MessageKindDto.voice => l10n.previewVoice,
  MessageKindDto.audio => l10n.previewAudio,
  MessageKindDto.document => l10n.previewDocument,
  MessageKindDto.sticker => l10n.previewSticker,
  MessageKindDto.location => l10n.previewLocation,
  MessageKindDto.vCard => l10n.previewContact,
  MessageKindDto.poll => l10n.previewPoll,
  MessageKindDto.system => l10n.previewSystem,
  MessageKindDto.text || MessageKindDto.unknown => l10n.previewUnknown,
};
