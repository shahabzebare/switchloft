// What an inbox row shows of its last message (spec M3-09, R4). The
// sender's name and the message's own text are first-strong isolates
// (U+2068 … U+2069), so each keeps its direction and the line keeps the
// UI's: "عمر خالد: Voice message" in English, "أنت: The new shelves" in
// Arabic.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/features/inbox/ui/chat_preview.dart';

final _en = lookupAppLocalizations(const Locale('en'));
final _ar = lookupAppLocalizations(const Locale('ar'));

/// [text] as a first-strong isolate.
String _fsi(String text) => '\u2068$text\u2069';

PreviewDto _preview(
  MessageKindDto kind, {
  String? text,
  bool fromMe = false,
  String? senderName,
  bool revoked = false,
}) => PreviewDto(
  kind: kind,
  text: text,
  fromMe: fromMe,
  senderName: senderName,
  revoked: revoked,
);

void main() {
  ChatPreviewText of(
    PreviewDto? preview, {
    bool group = false,
    AppLocalizations? l10n,
  }) => chatPreview(preview, group: group, l10n: l10n ?? _en);

  test('a text is its text, without an icon', () {
    expect(of(_preview(MessageKindDto.text, text: 'Hi there')), (
      icon: null,
      text: _fsi('Hi there'),
    ));
  });

  test('"You: " goes before what the account sent', () {
    final own = _preview(MessageKindDto.text, text: 'On my way', fromMe: true);
    expect(of(own).text, 'You: ${_fsi('On my way')}');
    expect(of(own, group: true).text, 'You: ${_fsi('On my way')}');
    expect(of(own, l10n: _ar).text, 'أنت: ${_fsi('On my way')}');
    final arabic = _preview(
      MessageKindDto.text,
      text: 'صورة جميلة',
      fromMe: true,
    );
    expect(of(arabic).text, 'You: ${_fsi('صورة جميلة')}');
  });

  test("the sender's name goes before others' messages in groups only", () {
    final theirs = _preview(
      MessageKindDto.text,
      text: 'Lunch after?',
      senderName: 'Alex Rivera',
    );
    expect(
      of(theirs, group: true).text,
      '${_fsi('Alex Rivera')}: ${_fsi('Lunch after?')}',
    );
    expect(of(theirs).text, _fsi('Lunch after?'), reason: 'a direct chat');
    final unnamed = _preview(MessageKindDto.text, text: 'Hi');
    expect(of(unnamed, group: true).text, _fsi('Hi'), reason: 'no name known');
    // The lead's screenshot: an Arabic sender in the English UI.
    final voice = _preview(MessageKindDto.voice, senderName: 'عمر خالد');
    expect(
      of(voice, group: true).text,
      '${_fsi('عمر خالد')}: ${_en.previewVoice}',
    );
  });

  test('media has its icon, and its caption or the name of its kind', () {
    final kinds = {
      MessageKindDto.image: (Icons.photo_camera_outlined, _en.previewPhoto),
      MessageKindDto.video: (Icons.videocam_outlined, _en.previewVideo),
      MessageKindDto.voice: (Icons.mic_none, _en.previewVoice),
      MessageKindDto.audio: (Icons.headphones_outlined, _en.previewAudio),
      MessageKindDto.document: (
        Icons.insert_drive_file_outlined,
        _en.previewDocument,
      ),
      MessageKindDto.sticker: (
        Icons.emoji_emotions_outlined,
        _en.previewSticker,
      ),
      MessageKindDto.location: (
        Icons.location_on_outlined,
        _en.previewLocation,
      ),
      MessageKindDto.vCard: (Icons.person_outline, _en.previewContact),
      MessageKindDto.poll: (Icons.poll_outlined, _en.previewPoll),
    };
    for (final MapEntry(key: kind, value: (icon, name)) in kinds.entries) {
      expect(of(_preview(kind)), (icon: icon, text: name), reason: '$kind');
      expect(of(_preview(kind, text: '')), (
        icon: icon,
        text: name,
      ), reason: '$kind, an empty caption');
      expect(of(_preview(kind, text: 'The plan')), (
        icon: icon,
        text: _fsi('The plan'),
      ), reason: '$kind, a caption');
    }
    final photo = _preview(MessageKindDto.image, fromMe: true);
    expect(of(photo), (icon: Icons.photo_camera_outlined, text: 'You: Photo'));
  });

  test('a deleted message says so, whatever it was', () {
    final gone = _preview(MessageKindDto.image, text: 'secret', revoked: true);
    expect(of(gone), (icon: Icons.block, text: _en.previewDeleted));
    final mine = _preview(
      MessageKindDto.text,
      text: 'oops',
      fromMe: true,
      revoked: true,
    );
    expect(of(mine), (icon: Icons.block, text: _en.previewDeletedByYou));
    final theirs = _preview(
      MessageKindDto.text,
      text: 'oops',
      senderName: 'Sam',
      revoked: true,
    );
    expect(
      of(theirs, group: true).text,
      _en.previewSender(_fsi('Sam'), _en.previewDeleted),
    );
  });

  test("a system line and a message the app can't show have their texts", () {
    expect(of(_preview(MessageKindDto.system, text: 'Sam joined')), (
      icon: Icons.info_outline,
      text: _fsi('Sam joined'),
    ));
    expect(of(_preview(MessageKindDto.system)), (
      icon: Icons.info_outline,
      text: _en.previewSystem,
    ));
    expect(of(_preview(MessageKindDto.unknown, text: 'raw')), (
      icon: Icons.help_outline,
      text: _en.previewUnknown,
    ));
  });

  test('no last message, or an empty text, shows nothing', () {
    expect(of(null), (icon: null, text: ''));
    expect(of(_preview(MessageKindDto.text)), (icon: null, text: ''));
  });
}
