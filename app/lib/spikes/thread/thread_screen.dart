import 'package:material_ui/material_ui.dart';

import 'frame_report.dart';
import 'thread_controller.dart';
import 'thread_source.dart';

/// The thread spike screen (spec P0-10). Stub.
class ThreadSpikeScreen extends StatefulWidget {
  const ThreadSpikeScreen({super.key, required this.source});

  final ThreadSource source;

  @override
  State<ThreadSpikeScreen> createState() => ThreadSpikeScreenState();
}

class ThreadSpikeScreenState extends State<ThreadSpikeScreen> {
  late final ThreadController controller = ThreadController(widget.source);
  final ScrollController scrollController = ScrollController();

  Future<FrameReport> runAutoScroll({double pixelsPerSecond = 6000}) async =>
      FrameReport.fromMicros(buildUs: [], rasterUs: []);

  @override
  void dispose() {
    scrollController.dispose();
    controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      CustomScrollView(controller: scrollController, slivers: const []);
}
