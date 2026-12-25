import 'package:material_ui/material_ui.dart';

import '../android_player.dart';
import '../format.dart';
import '../library_model.dart';
import 'settings_page.dart';

/// Measures what only a real phone can show.
class TestsGroup extends StatelessWidget {
  const TestsGroup({
    super.key,
    required this.model,
    required this.player,
    required this.onScrollTest,
  });

  final LibraryModel model;
  final AndroidPlayer player;
  final Future<void> Function() onScrollTest;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([model, player]),
    builder: (context, _) => SettingsGroup(
      title: 'Tests',
      children: [
        ListTile(
          title: const Text('Run the scroll test'),
          subtitle: const Text('Creates 10,000 tracks if needed, then scrolls for 15 seconds'),
          onTap: model.busy ? null : onScrollTest,
        ),
        ListTile(
          title: const Text('Locked screen test'),
          subtitle: Text(_lockText(player.lockReport)),
        ),
        if (model.showsTestLibrary) ...[
          ListTile(
            title: const Text('Back to my music'),
            onTap: model.busy ? null : model.showPhoneLibrary,
          ),
          ListTile(
            title: const Text('Delete the test tracks'),
            onTap: model.busy ? null : model.deleteTestLibrary,
          ),
        ],
      ],
    ),
  );

  static String _lockText(LockReport? report) {
    if (report == null) {
      return 'Play something, lock the phone for a while, then come back here';
    }
    final locked = formatDuration(report.locked);
    if (report.killed) return 'Failed: Android closed the app while the screen was off';
    final silent = report.silent.inSeconds;
    return 'Screen off for $locked. '
        '${silent == 0 ? 'Music never stopped' : 'No sound for $silent s'}. '
        'Glitches: ${report.glitches}';
  }
}
