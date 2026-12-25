import 'package:material_ui/material_ui.dart';

import '../player.dart';
import '../rust/api/player.dart' show Levelling;
import 'settings_page.dart';

class PlaybackGroup extends StatelessWidget {
  const PlaybackGroup({super.key, required this.player, this.more = const []});

  final Player player;

  /// What only some devices have.
  final List<Widget> more;

  @override
  Widget build(BuildContext context) => SettingsGroup(
    title: 'Playback',
    children: [
      ListenableBuilder(
        listenable: player,
        builder: (context, _) => ChoiceTile(
          title: 'Volume levelling',
          note:
              'Makes songs equally loud. Works for files that have ReplayGain tags. All others '
              'play as they are.',
          value: player.levelling,
          choices: const {
            Levelling.off: 'Off',
            Levelling.track: 'Every song equally loud',
            Levelling.album: 'Every album equally loud, quiet songs on it stay quiet',
          },
          onChanged: player.setLevelling,
        ),
      ),
      ...more,
    ],
  );
}
