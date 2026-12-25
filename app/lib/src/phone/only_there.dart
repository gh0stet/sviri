import '../motion.dart';

import 'package:material_ui/material_ui.dart';

import '../feedback.dart';
import '../phone_player.dart';
import 'parts.dart';
import 'phone_theme.dart';

/// Says that a song cannot play on this phone because only the computer has it, and offers ways out.
Future<void> showOnlyThere(BuildContext context, PhonePlayer player, OnlyThere song) =>
    showModalBottomSheet<void>(
      sheetAnimationStyle: context.sheetMotion,
      context: context,
      useRootNavigator: true,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (context) => _OnlyThereSheet(player: player, song: song),
    );

class _OnlyThereSheet extends StatelessWidget {
  const _OnlyThereSheet({required this.player, required this.song});

  final PhonePlayer player;
  final OnlyThere song;

  /// More than this is a library, and not something to download by the way.
  static const _mostAtOnce = 200;

  @override
  Widget build(BuildContext context) {
    final computer = player.computerName;
    final (:here, :missing) = song.rest;
    final behind = here.length + missing.length;
    final plays = song.start == null;
    void close(void Function() then) {
      Navigator.pop(context);
      then();
    }

    return SafeArea(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(20, 0, 20, 16),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: 10,
          children: [
            Semantics(
              header: true,
              child: Text(
                '${song.title} is not on this phone',
                style: const TextStyle(fontSize: 21, height: 1.25, fontWeight: FontWeight.w800),
              ),
            ),
            Text(
              [
                plays
                    ? 'It is only on $computer, so it plays on there.'
                    : 'It is only on $computer, and you chose to play on this phone.',
                if (behind > 0)
                  here.isEmpty
                      ? 'None of the ${countSongs(behind)} after it are on this phone either.'
                      : 'Of the ${countSongs(behind)} after it, ${here.length} can play here.',
              ].join(' '),
              style: TextStyle(fontSize: 15, height: 1.45, color: context.colors.onSurfaceVariant),
            ),
            const SizedBox(height: 4),
            if (song.track != null)
              LargeButton(
                label: 'Download and play here',
                icon: Icons.download_rounded,
                onPressed: () => close(() => player.downloadThenPlayHere(song)),
              ),
            if (song.track != null && missing.isNotEmpty && missing.length <= _mostAtOnce)
              LargeButton(
                label: 'Download it and the ${missing.length} after it',
                icon: Icons.download_for_offline_outlined,
                quiet: true,
                onPressed: () => close(() => player.downloadThenPlayHere(song, more: missing)),
              ),
            if (here.isNotEmpty)
              LargeButton(
                label: here.length == 1
                    ? 'Play the one that is here'
                    : 'Play the ${here.length} that are here',
                icon: Icons.smartphone_rounded,
                quiet: true,
                onPressed: () => close(() => player.playHereInstead(here)),
              ),
            LargeButton(
              label: plays ? 'Keep playing on $computer' : 'Play on $computer',
              icon: Icons.laptop_rounded,
              quiet: true,
              onPressed: () => close(() => song.start?.call()),
            ),
          ],
        ),
      ),
    );
  }
}
