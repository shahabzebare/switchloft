import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../text/text_direction.dart';
import '../theme/theme.dart';

/// What an [Avatar] stands for, which picks the icon of its placeholder.
enum AvatarKind {
  /// A person: their initials.
  person,

  /// A group: a group icon (spec M3-17, R8).
  group,

  /// A broadcast list: a megaphone.
  broadcast,
}

/// A grapheme that starts a word and can stand for it: a letter, or a
/// symbol such as an emoji. A digit or a sign, such as a phone number's `+`,
/// can't.
final RegExp _initial = RegExp(r'[\p{L}\p{So}]', unicode: true);

/// The initials of [name] (spec M3-17, R8): the first grapheme of each of
/// its first two words, a letter of any script or an emoji, upper-cased.
/// A word that starts with neither, such as a phone number, gives none, so
/// "+1 555 0100" has no initials.
String avatarInitials(String name) {
  final letters = [
    for (final word in name.trim().split(RegExp(r'\s+')).take(2))
      if (word.isNotEmpty && _initial.hasMatch(word.characters.first))
        word.characters.first,
  ];
  return letters.join().toUpperCase();
}

/// A round avatar (spec M3-17, R8): the picture at [path] when there is
/// one, else a placeholder tinted with [tint] (the session's color): the
/// name's initials, or an icon for a group, a broadcast list, or a name
/// without initials. The picture is decoded at the size it is drawn, and a
/// file that is gone shows the placeholder.
class Avatar extends StatelessWidget {
  /// The avatar of [name].
  const Avatar({
    super.key,
    required this.name,
    required this.tint,
    this.path,
    this.kind = AvatarKind.person,
    this.size = 44,
  });

  /// Who it stands for: where the initials come from.
  final String name;

  /// The placeholder's color.
  final Color tint;

  /// The picture on this computer, from the core.
  final String? path;

  /// What it stands for.
  final AvatarKind kind;

  /// Its width and height.
  final double size;

  @override
  Widget build(BuildContext context) {
    final path = this.path;
    final placeholder = _Placeholder(
      name: name,
      tint: tint,
      kind: kind,
      size: size,
    );
    if (path == null) return placeholder;
    final pixels = (size * MediaQuery.devicePixelRatioOf(context)).round();
    return ExcludeSemantics(
      child: ClipOval(
        child: Image.file(
          File(path),
          width: size,
          height: size,
          fit: BoxFit.cover,
          cacheWidth: pixels,
          gaplessPlayback: true,
          errorBuilder: (_, _, _) => placeholder,
        ),
      ),
    );
  }
}

/// The circle until there is a picture.
class _Placeholder extends StatelessWidget {
  const _Placeholder({
    required this.name,
    required this.tint,
    required this.kind,
    required this.size,
  });

  final String name;
  final Color tint;
  final AvatarKind kind;
  final double size;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final initials = avatarInitials(name);
    final icon = switch (kind) {
      AvatarKind.group => Icons.group_outlined,
      AvatarKind.broadcast => Icons.campaign_outlined,
      AvatarKind.person when initials.isEmpty => Icons.person_outline,
      AvatarKind.person => null,
    };
    return ExcludeSemantics(
      child: Container(
        width: size,
        height: size,
        alignment: AlignmentDirectional.center,
        decoration: BoxDecoration(
          color: Color.alphaBlend(tint.withValues(alpha: 0.18), colors.surface),
          shape: BoxShape.circle,
        ),
        child: icon != null
            ? Icon(icon, size: size / 2, color: colors.ink2)
            : Text(
                initials,
                maxLines: 1,
                // The name's own direction (plan §5.5): "🎉P" stays in its
                // order in an Arabic window.
                textDirection: switch (firstStrongDirection(name)) {
                  StrongDirection.rtl => TextDirection.rtl,
                  StrongDirection.ltr || null => TextDirection.ltr,
                },
                style: Theme.of(context).textTheme.titleSmall
                    ?.copyWith(color: colors.ink, fontWeight: FontWeight.w600),
              ),
      ),
    );
  }
}
