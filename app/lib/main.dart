import 'package:material_ui/material_ui.dart';

import 'app.dart';
import 'core/window.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  initWindow();
  runApp(const SwitchloftApp());
}
