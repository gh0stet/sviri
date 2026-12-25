import 'dart:async';
import 'dart:io' show File;

import 'android_player.dart';

import 'package:material_ui/material_ui.dart';

import 'computer_controls.dart';
import 'cover.dart';
import 'motion.dart';
import 'phone/phone_theme.dart';
import 'phone/player_route.dart';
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
      if (player.cover case final cover? when cover.isNotEmpty) {
        // Ready for its way to the large player, see [flyingCover].
        unawaited(precacheImage(FileImage(File(cover)), context, onError: (_, _) {}));
      }
      return AnimatedSize(
        duration: Motion.long,
        curve: Motion.travel,
        alignment: Alignment.topCenter,
        child: player.hasTrack ? _bar() : const SizedBox(width: double.infinity),
      );
    },
  );

  Widget _bar() => Padding(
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
                if (player.paired || player.here.output?.kind == PhoneOutputKind.bluetooth)
                  _OutputPill(player: player),
                IconButton(
                  tooltip: player.playing ? 'Pause' : 'Play',
                  onPressed: player.toggle,
                  style: IconButton.styleFrom(
                    foregroundColor: SviriColors.peach,
                    minimumSize: const Size(52, 64),
                  ),
                  icon: PlayIcon(playing: player.playing, size: 32),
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

  Widget _song() => GestureDetector(
    onVerticalDragEnd: (drag) {
      if ((drag.primaryVelocity ?? 0) < -200) onOpen();
    },
    child: InkWell(
      onTap: onOpen,
      child: Semantics(
        button: true,
        hint: 'Show the player',
        child: Padding(
          padding: const EdgeInsets.only(left: 10),
          child: Row(
            children: [
              Hero(
                tag: coverTag,
                createRectTween: coverWay,
                flightShuttleBuilder: coverFlight(player.cover),
                child: Swap(
                  child: Cover(
                    key: ValueKey(player.cover),
                    path: player.cover,
                    size: 44,
                    radius: 8,
                  ),
                ),
              ),
              const SizedBox(width: 11),
              Expanded(
                child: Swap(
                  alignment: Alignment.centerLeft,
                  child: Column(
                    key: ValueKey((player.title, player.artist, player.error)),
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
              ),
              const SizedBox(width: 8),
            ],
          ),
        ),
      ),
    ),
  );
}

/// Play or pause, one turning into the other.
class PlayIcon extends StatelessWidget {
  const PlayIcon({super.key, required this.playing, required this.size});

  final bool playing;
  final double size;

  @override
  Widget build(BuildContext context) => Swap(
    grow: true,
    child: Icon(
      playing ? Icons.pause_rounded : Icons.play_arrow_rounded,
      key: ValueKey(playing),
      size: size,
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
                  there ? Icons.laptop_rounded : outputIcon(player.here.output),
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
          PressScale(
            scale: 0.9,
            child: IconButton(
              tooltip: player.playing ? 'Pause' : 'Play',
              style: IconButton.styleFrom(
                backgroundColor: SviriColors.peach,
                foregroundColor: SviriColors.deep,
                fixedSize: Size.square(size),
                padding: EdgeInsets.zero,
              ),
              iconSize: size * 0.58,
              onPressed: player.toggle,
              icon: PlayIcon(playing: player.playing, size: size * 0.58),
            ),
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
