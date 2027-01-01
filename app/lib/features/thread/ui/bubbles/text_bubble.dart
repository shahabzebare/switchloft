import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';
import 'package:url_launcher/url_launcher.dart';

import '../../../../core/bridge/core_api.dart';
import '../../../../core/l10n/l10n.dart';
import '../../../../core/text/format_spans.dart';
import '../../../../core/text/whatsapp_format.dart';
import '../../../../core/theme/tokens.dart';
import '../../../../core/widgets/message_kind.dart';
import '../../format/mentions.dart';
import 'ack_ticks.dart';
import 'bubble_layout.dart';
import 'bubble_selection.dart';
import 'bubble_style.dart';
import 'quote_block.dart';
import 'reaction_chips.dart';
import 'sender_name.dart';

export 'bubble_style.dart' show bubbleTextStyle;

// A message's bubble (spec M3-11): its sender in a group, the message it
// answers, its formatted text or the deleted placeholder, "Edited", its
// time and ticks, and its reactions under it. Media bubbles are #77's.

/// Opens a link outside the app.
typedef LinkLauncher = Future<bool> Function(Uri uri);

/// Opens [uri] in the default browser.
Future<bool> launchLinkExternally(Uri uri) =>
    launchUrl(uri, mode: LaunchMode.externalApplication);

/// The local `HH:mm` of [ts], in Unix seconds.
String bubbleTime(int ts) {
  final time = DateTime.fromMillisecondsSinceEpoch(ts * 1000);
  String two(int n) => n.toString().padLeft(2, '0');
  return '${two(time.hour)}:${two(time.minute)}';
}

/// Directional isolates (U+2066 to U+2069), which steer layout only.
final RegExp _isolates = RegExp('[\u2066-\u2069]');

/// Styles for text that is only read, never drawn.
const _plainStyles = FormatStyles(
  bold: TextStyle(),
  italic: TextStyle(),
  strike: TextStyle(),
  code: TextStyle(),
  codeBlock: TextStyle(),
  quote: TextStyle(),
  link: TextStyle(),
  mention: TextStyle(),
);

/// What a screen reader says of [message] (spec M3-11, R10): its sender
/// ("You" for the account's own), a summary of its content, its time,
/// "Edited", its ticks' status and its reactions. [nodes] is its parsed
/// text, when the caller has it.
String bubbleSemanticsLabel(
  MessageDto message,
  AppLocalizations l10n, {
  List<FormatNode>? nodes,
}) {
  final separator = l10n.threadNamesSeparator;
  final body = message.body ?? '';
  final text = body.isEmpty
      ? ''
      : buildFormattedSpan(
          nodes ?? parseWhatsApp(body),
          _plainStyles,
          mentionName: mentionNamer(message.mentions),
        ).toPlainText().replaceAll(_isolates, '');
  final content = message.revoked
      ? (message.fromMe ? l10n.previewDeletedByYou : l10n.previewDeleted)
      : message.kind == MessageKindDto.text
      ? text
      : [
          messageKindName(message.kind, l10n),
          if (text.isNotEmpty) text,
        ].join(separator);
  final ticks = message.revoked ? null : tickStateOf(message);
  final reactions = message.revoked ? const <ReactionDto>[] : message.reactions;
  return [
    if (message.fromMe)
      l10n.threadYou
    else if (message.sender case final sender?)
      sender.displayName,
    if (content.isNotEmpty) content,
    bubbleTime(message.ts),
    if (message.edited && !message.revoked) l10n.threadEdited,
    if (ticks != null) tickStatus(ticks, l10n),
    if (reactions.isNotEmpty)
      l10n.threadReactionsSummary(
        reactions.map((r) => '${r.emoji} ${r.count}').join(separator),
      ),
  ].join(separator);
}

/// One message's bubble, at the end for own messages and at the start for
/// others, with its reactions under it.
class TextBubble extends StatelessWidget {
  /// The bubble of [message], at most [maxWidth] wide inside.
  const TextBubble({
    super.key,
    required this.message,
    required this.maxWidth,
    this.showSender = true,
    this.launchLink = launchLinkExternally,
    this.onQuoteTap,
    this.nodes,
  });

  /// The message.
  final MessageDto message;

  /// The widest the bubble's content may be.
  final double maxWidth;

  /// Whether a received message shows who sent it, as in a group.
  final bool showSender;

  /// Opens a tapped link.
  final LinkLauncher launchLink;

  /// Jumps to a quoted message that is stored (R4).
  final ValueChanged<MsgRef>? onQuoteTap;

  /// The message's parsed text, from the thread's cache; parsed here when
  /// null.
  final List<FormatNode>? nodes;

  static const double _padding = 8;
  static const double _metaHeight = 17;

  /// The bubbles built so far, in debug builds: a test counts rebuilds with
  /// it (spec M3-10, R8).
  @visibleForTesting
  static int debugBuilds = 0;

  @override
  Widget build(BuildContext context) {
    assert(() {
      debugBuilds++;
      return true;
    }());
    final l10n = context.l10n;
    final brightness = Theme.of(context).brightness;
    final m = message;
    final ink = SwitchloftBubbleColors.of(brightness, outgoing: m.fromMe);
    final revoked = m.revoked;
    final sender = m.sender;
    final quoted = revoked ? null : m.quoted;
    final body = revoked ? '' : (m.body ?? '');
    final ticks = revoked ? null : tickStateOf(m);
    final reactions = revoked ? const <ReactionDto>[] : m.reactions;
    final metaStyle = bubbleMetaStyle(ink.meta);

    final content = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        // Only the text is selectable (R11): the sender, quote and
        // placeholder aren't.
        if (!m.fromMe && showSender && sender != null)
          SelectionContainer.disabled(
            child: SenderName(
              name: sender.displayName,
              color: senderNameColor(sender.id, brightness),
            ),
          ),
        if (quoted != null)
          SelectionContainer.disabled(
            child: QuoteBlock(
              key: ValueKey('quote-${m.pk}'),
              quoted: quoted,
              ink: ink,
              onTap: onQuoteTap,
            ),
          ),
        if (revoked)
          SelectionContainer.disabled(
            child: _Deleted(
              key: ValueKey('deleted-${m.pk}'),
              own: m.fromMe,
              ink: ink,
            ),
          )
        else if (body.isNotEmpty)
          TextBody(
            key: ValueKey('body-${m.pk}'),
            text: body,
            nodes: nodes,
            mentions: m.mentions,
            ink: ink,
            launchLink: launchLink,
          ),
      ],
    );
    // One height with ticks or without, so a bubble's height doesn't change
    // with its ticks.
    final meta = SelectionContainer.disabled(
      child: Container(
        height: _metaHeight,
        padding: const EdgeInsetsDirectional.only(start: 8, top: 2),
        child: Row(
          key: ValueKey('meta-${m.pk}'),
          mainAxisSize: MainAxisSize.min,
          children: [
            if (m.edited && !revoked) ...[
              Text(l10n.threadEdited, style: metaStyle),
              const SizedBox(width: 4),
            ],
            Text(
              bubbleTime(m.ts),
              key: ValueKey('time-${m.pk}'),
              style: metaStyle,
            ),
            if (ticks != null) ...[
              const SizedBox(width: 3),
              AckTicks(
                key: ValueKey('ticks-${m.pk}'),
                state: ticks,
                kind: m.kind,
                ink: ink,
              ),
            ],
          ],
        ),
      ),
    );
    final layout = BubbleLayout(content: content, meta: meta);
    final bubble = ConstrainedBox(
      constraints: BoxConstraints(
        minWidth: 64,
        maxWidth: maxWidth + 2 * _padding,
      ),
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: ink.bubble,
          borderRadius: BorderRadius.circular(8),
        ),
        child: Padding(
          padding: const EdgeInsetsDirectional.fromSTEB(
            _padding,
            6,
            _padding,
            4,
          ),
          child: layout,
        ),
      ),
    );
    return Padding(
      padding: const EdgeInsetsDirectional.symmetric(
        horizontal: 12,
        vertical: 2,
      ),
      child: Align(
        alignment: m.fromMe
            ? AlignmentDirectional.centerEnd
            : AlignmentDirectional.centerStart,
        child: Semantics(
          container: true,
          excludeSemantics: true,
          label: bubbleSemanticsLabel(m, l10n, nodes: nodes),
          child: Column(
            crossAxisAlignment: m.fromMe
                ? CrossAxisAlignment.end
                : CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              // A drag from anywhere in the bubble selects its text.
              if (revoked || body.isEmpty)
                bubble
              else
                BubbleSelection(text: body, child: bubble),
              if (reactions.isNotEmpty)
                Padding(
                  padding: const EdgeInsetsDirectional.only(
                    top: 2,
                    start: 6,
                    end: 6,
                  ),
                  child: ReactionChips(pk: m.pk, reactions: reactions),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The placeholder of a message deleted for everyone (R5).
class _Deleted extends StatelessWidget {
  const _Deleted({super.key, required this.own, required this.ink});

  final bool own;
  final BubbleInk ink;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final text = own ? l10n.previewDeletedByYou : l10n.previewDeleted;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(Icons.block, size: 15, color: ink.meta),
        const SizedBox(width: 4),
        Flexible(
          child: Text(
            text,
            style: bubbleTextStyle(context)
                .copyWith(fontStyle: FontStyle.italic, color: ink.meta),
          ),
        ),
      ],
    );
  }
}

/// A tap recognizer for links that counts live instances in debug builds,
/// so tests can check that bubbles dispose them.
class LinkTapRecognizer extends TapGestureRecognizer {
  /// A recognizer.
  LinkTapRecognizer() {
    assert(() {
      debugLiveCount++;
      return true;
    }());
  }

  /// Recognizers created and not yet disposed (debug builds only).
  @visibleForTesting
  static int debugLiveCount = 0;

  @override
  void dispose() {
    assert(() {
      debugLiveCount--;
      return true;
    }());
    super.dispose();
  }
}

/// The formatted text of a bubble, in the direction of its first strong
/// letter, or the app's without one (R1 to R3, R10). Owns the recognizers
/// for its links and disposes them.
class TextBody extends StatefulWidget {
  /// [text], formatted in [ink], with its links opened by [launchLink] and
  /// its mentions named from [mentions].
  const TextBody({
    super.key,
    required this.text,
    required this.launchLink,
    required this.ink,
    this.nodes,
    this.mentions = const [],
  });

  /// The message text, with WhatsApp's markers.
  final String text;

  /// [text], parsed; parsed here when null.
  final List<FormatNode>? nodes;

  /// Whom the message mentions (R3).
  final List<PersonDto> mentions;

  /// The colors of the bubble.
  final BubbleInk ink;

  /// Opens a tapped link.
  final LinkLauncher launchLink;

  @override
  State<TextBody> createState() => _TextBodyState();
}

class _TextBodyState extends State<TextBody> {
  final List<LinkTapRecognizer> _recognizers = [];
  TextSpan? _span;
  FormatStyles? _styles;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _styles = _formatStyles(context, widget.ink);
    _span = null;
  }

  @override
  void didUpdateWidget(TextBody oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.ink != widget.ink) {
      _styles = _formatStyles(context, widget.ink);
      _span = null;
    }
    if (oldWidget.text != widget.text ||
        oldWidget.nodes != widget.nodes ||
        // Each update from the core is a new list: compare the people.
        !listEquals(oldWidget.mentions, widget.mentions) ||
        oldWidget.launchLink != widget.launchLink) {
      _span = null;
    }
  }

  TextSpan _buildSpan() {
    // The current RichText still holds the old recognizers until this frame
    // is laid out, so dispose them after the frame.
    final old = List.of(_recognizers);
    _recognizers.clear();
    if (old.isNotEmpty) {
      SchedulerBinding.instance.addPostFrameCallback((_) {
        for (final recognizer in old) {
          recognizer.dispose();
        }
      });
    }
    return buildFormattedSpan(
      widget.nodes ?? parseWhatsApp(widget.text),
      _styles!,
      linkRecognizer: (url) {
        final recognizer = LinkTapRecognizer()..onTap = () => _open(url);
        _recognizers.add(recognizer);
        return recognizer;
      },
      mentionName: mentionNamer(widget.mentions),
    );
  }

  void _open(String url) {
    final uri = Uri.tryParse(url);
    if (uri == null || (uri.scheme != 'https' && uri.scheme != 'http')) return;
    unawaited(widget.launchLink(uri));
  }

  @override
  void dispose() {
    for (final recognizer in _recognizers) {
      recognizer.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Text.rich(
      _span ??= _buildSpan(),
      textDirection: ownDirection(widget.text, Directionality.of(context)),
      style: bubbleTextStyle(context).copyWith(color: widget.ink.body),
    );
  }

  static FormatStyles _formatStyles(BuildContext context, BubbleInk ink) =>
      FormatStyles(
        bold: const TextStyle(fontWeight: FontWeight.w700),
        italic: const TextStyle(fontStyle: FontStyle.italic),
        strike: const TextStyle(decoration: TextDecoration.lineThrough),
        code: TextStyle(
          fontFamily: SwitchloftFonts.mono,
          fontSize: 13,
          backgroundColor: ink.body.withValues(alpha: 0.08),
        ),
        codeBlock: const TextStyle(
          fontFamily: SwitchloftFonts.mono,
          fontSize: 13,
        ),
        quote: TextStyle(color: ink.meta),
        link: TextStyle(
          color: ink.link,
          decoration: TextDecoration.underline,
          decorationColor: ink.link,
        ),
        mention: TextStyle(color: ink.mention, fontWeight: FontWeight.w600),
      );
}
