import 'package:material_ui/material_ui.dart';

import 'computer_controls.dart';
import 'cover.dart';
import 'phone_player.dart';
import 'player.dart';
import 'seek_bar.dart';

class PlayerBar extends StatelessWidget {
  const PlayerBar({super.key, required this.player, required this.onOpen});

  final PhonePlayer player;

  /// A tap on the song.
  final VoidCallback onOpen;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      if (!player.hasTrack) return const SizedBox.shrink();
      final text = Theme.of(context).textTheme;
      return Material(
        color: Theme.of(context).colorScheme.surfaceContainer,
        child: SafeArea(
          top: false,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              SeekBar(player: player),
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 8, 8),
                child: Row(
                  children: [
                    Expanded(
                      child: InkWell(
                        onTap: onOpen,
                        child: Semantics(
                          button: true,
                          hint: 'Show the rating and lyrics',
                          child: Row(
                            children: [
                              Cover(path: player.cover, size: 48),
                              const SizedBox(width: 12),
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    Text(
                                      player.title!,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: text.titleSmall,
                                    ),
                                    Text(
                                      player.error ?? player.artist ?? '',
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: text.bodySmall,
                                    ),
                                    if (player.computer != null)
                                      Text(
                                        'On ${player.computerName}',
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: text.bodySmall!.copyWith(
                                          color: Theme.of(context).colorScheme.primary,
                                        ),
                                      ),
                                  ],
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                    if (player.paired)
                      IconButton(
                        tooltip: 'Choose where to play',
                        onPressed: () => showOutputSheet(context, player),
                        icon: Icon(player.computer == null ? Icons.smartphone : Icons.computer),
                      ),
                    PlayerButtons(player: player),
                  ],
                ),
              ),
            ],
          ),
        ),
      );
    },
  );
}

/// Previous, play or pause, and next.
class PlayerButtons extends StatelessWidget {
  const PlayerButtons({super.key, required this.player});

  final Player player;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (_, _) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        IconButton(
          tooltip: 'Previous',
          onPressed: player.previous,
          icon: const Icon(Icons.skip_previous),
        ),
        IconButton.filled(
          tooltip: player.playing ? 'Pause' : 'Play',
          onPressed: player.toggle,
          icon: Icon(player.playing ? Icons.pause : Icons.play_arrow),
        ),
        IconButton(tooltip: 'Next', onPressed: player.next, icon: const Icon(Icons.skip_next)),
      ],
    ),
  );
}
