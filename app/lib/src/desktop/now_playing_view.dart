import 'dart:math';

import 'package:material_ui/material_ui.dart';

import '../star_rating.dart';
import 'desktop_player.dart';
import 'large_cover.dart';

/// The current song with a large cover, to the left of the queue.
class NowPlayingView extends StatelessWidget {
  const NowPlayingView({
    super.key,
    required this.player,
    required this.onFullScreen,
    required this.onRate,
  });

  final DesktopPlayer player;
  final VoidCallback onFullScreen;
  final ValueChanged<int> onRate;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      if (!player.hasTrack) return const Center(child: Text('Nothing is playing'));
      final text = Theme.of(context).textTheme;
      final muted = Theme.of(context).colorScheme.onSurfaceVariant;
      final album = player.track?.album ?? '';
      return LayoutBuilder(
        builder: (context, constraints) {
          // The text below takes about 150.
          final size = max(96.0, min(constraints.maxWidth - 64, constraints.maxHeight - 214));
          return Center(
            child: SingleChildScrollView(
              padding: const EdgeInsets.all(32),
              child: SizedBox(
                width: size,
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Tooltip(
                      message: 'Full screen',
                      waitDuration: const Duration(milliseconds: 700),
                      child: GestureDetector(
                        onTap: onFullScreen,
                        child: MouseRegion(
                          cursor: SystemMouseCursors.click,
                          child: LargeCover(player: player, size: size),
                        ),
                      ),
                    ),
                    const SizedBox(height: 20),
                    Text(
                      player.title!,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: text.headlineSmall!.copyWith(fontWeight: FontWeight.w800),
                    ),
                    const SizedBox(height: 4),
                    Text(
                      [player.artistOrFolder, album].where((part) => part.isNotEmpty).join(' · '),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: text.bodyLarge!.copyWith(color: muted),
                    ),
                    if (player.trackId != null) ...[
                      const SizedBox(height: 10),
                      StarRating(stars: player.track!.rating, size: 22, onRate: onRate),
                    ],
                  ],
                ),
              ),
            ),
          );
        },
      );
    },
  );
}
