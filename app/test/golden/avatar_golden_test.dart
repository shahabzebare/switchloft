@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/widgets/avatar.dart';
import 'package:switchloft/features/inbox/ui/session_color.dart';

import 'golden_harness.dart';

// The avatar placeholders (spec M3-17, AC5): Latin, Arabic and emoji names,
// a name without initials, a group and a broadcast list, each on a session
// color, at the inbox's size and twice that, in {light, dark} × {LTR, RTL}.
// Made and compared on Linux only: CI's Linux job compares them, and CI's
// manual run with update_goldens makes them.

/// Each placeholder: its name, kind and session color.
const _avatars = [
  ('Lina Haddad', AvatarKind.person, 0),
  ('سارة أحمد', AvatarKind.person, 1),
  ('🎉 Party crew', AvatarKind.person, 2),
  ('+1 555 0100', AvatarKind.person, 3),
  ('Family', AvatarKind.group, 4),
  ('Announcements', AvatarKind.broadcast, 5),
];

class _Placeholders extends StatelessWidget {
  const _Placeholders();

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return ColoredBox(
      color: colors.bg,
      child: Padding(
        padding: const EdgeInsetsDirectional.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (final size in [44.0, 88.0])
              Padding(
                padding: const EdgeInsetsDirectional.only(bottom: 16),
                child: Row(
                  children: [
                    for (final (name, kind, color) in _avatars)
                      Padding(
                        padding: const EdgeInsetsDirectional.only(end: 12),
                        child: Avatar(
                          name: name,
                          kind: kind,
                          tint: sessionColor(colors, color),
                          size: size,
                        ),
                      ),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}

void main() {
  goldenMatrix(
    'avatar_placeholders',
    (_) => const _Placeholders(),
    size: const Size(640, 200),
  );
}
