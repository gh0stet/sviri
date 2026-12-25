import 'package:material_ui/material_ui.dart';

import 'computer_controls.dart';
import 'cover.dart';
import 'phone/phone_theme.dart';
import 'phone/position.dart';
import 'phone_player.dart';
import 'player.dart';
import 'theme.dart';

/// The current song, above the tabs of the phone app.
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
      return Padding(
        padding: const EdgeInsets.fromLTRB(10, 0, 10, 0),
        child: Material(
          color: SviriColors.burgundy,
          borderRadius: BorderRadius.circular(16),
          clipBehavior: Clip.antiAlias,
          child: Stack(
            children: [
              SizedBox(
                height: 64,
                child: Row(
                  children: [
                    Expanded(child: _song()),
                    if (player.paired) _OutputPill(player: player),
                    IconButton(
                      tooltip: player.playing ? 'Pause' : 'Play',
                      onPressed: player.toggle,
                      style: IconButton.styleFrom(
                        foregroundColor: SviriColors.peach,
                        minimumSize: const Size(52, 64),
                      ),
                      icon: Icon(
                        player.playing ? Icons.pause_rounded : Icons.play_arrow_rounded,
                        size: 32,
                      ),
                    ),
                    const SizedBox(width: 4),
                  ],
                ),
              ),
              Positioned(left: 0, right: 0, bottom: 0, child: ProgressLine(player: player)),
            ],
          ),
        ),
      );
    },
  );

  Widget _song() => InkWell(
    onTap: onOpen,
    child: Semantics(
      button: true,
      hint: 'Show the player',
      child: Padding(
        padding: const EdgeInsets.only(left: 10),
        child: Row(
          children: [
            Cover(path: player.cover, size: 44, radius: 8),
            const SizedBox(width: 11),
            Expanded(
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    player.title!,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      fontSize: 15,
                      fontWeight: FontWeight.w600,
                      color: onBurgundy,
                    ),
                  ),
                  if (player.error ?? player.artist case final text? when text.isNotEmpty)
                    Text(
                      text,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(fontSize: 13.5, color: onBurgundyMuted),
                    ),
                ],
              ),
            ),
            const SizedBox(width: 8),
          ],
        ),
      ),
    ),
  );
}

/// Says which device plays, and opens the choice.
class _OutputPill extends StatelessWidget {
  const _OutputPill({required this.player});

  final PhonePlayer player;

  @override
  Widget build(BuildContext context) {
    final there = player.computer != null;
    return Tooltip(
      message: 'Choose where to play',
      child: Material(
        color: SviriColors.deep,
        shape: const StadiumBorder(),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: () => showOutputSheet(context, player),
          child: Container(
            height: 44,
            padding: const EdgeInsets.symmetric(horizontal: 13),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              spacing: 8,
              children: [
                Icon(
                  there ? Icons.laptop_rounded : Icons.smartphone_rounded,
                  size: 18,
                  color: SviriColors.peach,
                ),
                Text(
                  there ? 'Laptop' : 'Phone',
                  style: const TextStyle(
                    fontSize: 14,
                    fontWeight: FontWeight.w600,
                    color: SviriColors.peach,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Previous, play or pause, and next, on burgundy.
class PlayerButtons extends StatelessWidget {
  const PlayerButtons({
    super.key,
    required this.player,
    this.size = 50,
    this.gap = 0,
    this.stepColor = onBurgundy,
  });

  final Player player;

  /// Of the round button in the middle.
  final double size;
  final double gap;
  final Color stepColor;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (_, _) {
      final step = IconButton.styleFrom(
        foregroundColor: stepColor,
        minimumSize: const Size.square(48),
      );
      return Row(
        mainAxisSize: MainAxisSize.min,
        spacing: gap,
        children: [
          IconButton(
            tooltip: 'Previous',
            style: step,
            iconSize: size * 0.5,
            onPressed: player.previous,
            icon: const Icon(Icons.skip_previous_rounded),
          ),
          IconButton(
            tooltip: player.playing ? 'Pause' : 'Play',
            style: IconButton.styleFrom(
              backgroundColor: SviriColors.peach,
              foregroundColor: SviriColors.deep,
              fixedSize: Size.square(size),
              padding: EdgeInsets.zero,
            ),
            iconSize: size * 0.58,
            onPressed: player.toggle,
            icon: Icon(player.playing ? Icons.pause_rounded : Icons.play_arrow_rounded),
          ),
          IconButton(
            tooltip: 'Next',
            style: step,
            iconSize: size * 0.5,
            onPressed: player.next,
            icon: const Icon(Icons.skip_next_rounded),
          ),
        ],
      );
    },
  );
}
