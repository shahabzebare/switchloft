import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

/// The desktop shell: the rail beside the routed content (spec M1-17, R2).
class AppShell extends StatelessWidget {
  /// A shell around [navigationShell], which holds the open branch.
  const AppShell({super.key, required this.navigationShell});

  /// The routed content.
  final StatefulNavigationShell navigationShell;

  @override
  Widget build(BuildContext context) => Scaffold(body: navigationShell);
}
