import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../motion.dart';
import '../rust/api/playlists.dart';
import 'phone_app.dart';
import 'phone_theme.dart';
import 'playlist_cover.dart';
import 'recents.dart';

/// A large cover with a name below it.
class CoverCard extends StatelessWidget {
  const CoverCard({
    super.key,
    this.cover,
    this.picture,
    required this.title,
    required this.subtitle,
    required this.onTap,
    this.size = 136,
  });

  final String? cover;

  /// In place of the cover, as large as the card is wide.
  final Widget? picture;
  final String title;
  final String subtitle;
  final VoidCallback onTap;
  final double size;

  /// Of the two lines below the cover.
  static const textHeight = 50.0;

  @override
  Widget build(BuildContext context) => SizedBox(
    width: size,
    child: PressScale(
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: onTap,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            picture ?? Cover(path: cover, size: size, radius: 14),
            const SizedBox(height: 8),
            Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(fontSize: 15, height: 1.25, fontWeight: FontWeight.w600),
            ),
            Text(
              subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(fontSize: 13.5, height: 1.3, color: context.colors.onSurfaceVariant),
            ),
          ],
        ),
      ),
    ),
  );
}

/// Cards next to each other that can be scrolled sideways.
class CardRow extends StatelessWidget {
  const CardRow({super.key, required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => SizedBox(
    height: 136 + MediaQuery.textScalerOf(context).scale(CoverCard.textHeight),
    child: ListView.separated(
      scrollDirection: Axis.horizontal,
      padding: const EdgeInsets.symmetric(horizontal: 20),
      itemCount: children.length,
      separatorBuilder: (_, _) => const SizedBox(width: 14),
      itemBuilder: (_, index) => children[index],
    ),
  );
}

/// Cards in two columns, or more on a wide screen.
class CardGrid extends StatelessWidget {
  const CardGrid({super.key, required this.count, required this.card});

  final int count;
  final Widget Function(int index, double size) card;

  @override
  Widget build(BuildContext context) {
    final width = MediaQuery.sizeOf(context).width - 40;
    final columns = (width / 220).ceil().clamp(2, 8);
    final size = (width - 14 * (columns - 1)) / columns;
    return SliverPadding(
      padding: const EdgeInsets.fromLTRB(20, 0, 20, 16),
      sliver: SliverGrid.builder(
        gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
          crossAxisCount: columns,
          crossAxisSpacing: 14,
          mainAxisSpacing: 14,
          mainAxisExtent: size + MediaQuery.textScalerOf(context).scale(CoverCard.textHeight),
        ),
        itemCount: count,
        itemBuilder: (_, index) => card(index, size),
      ),
    );
  }
}

/// A playlist, which opens.
class PlaylistCard extends StatelessWidget {
  const PlaylistCard({super.key, required this.playlist, required this.summary, this.size = 136});

  final Playlist playlist;
  final PlaylistSummary summary;
  final double size;

  @override
  Widget build(BuildContext context) => CoverCard(
    picture: PlaylistCover(playlist: playlist, summary: summary, size: size, radius: 14),
    title: playlist.name,
    subtitle: 'Playlist, ${countSongs(summary.count)}',
    size: size,
    onTap: () => PhoneApp.of(context).model.openPlaylist(playlist.id),
  );
}

/// What was played last: a playlist, or the song at [index] of [songs].
class RecentCard extends StatelessWidget {
  const RecentCard({super.key, required this.recent, required this.songs, this.size = 136});

  final RecentItem recent;
  final Int64List songs;
  final double size;

  @override
  Widget build(BuildContext context) => switch (recent) {
    RecentPlaylist(:final playlist, :final summary) => PlaylistCard(
      playlist: playlist,
      summary: summary,
      size: size,
    ),
    RecentTrack(:final track, :final index) => CoverCard(
      cover: track.cover,
      title: track.title,
      subtitle: track.artist.isEmpty ? track.folder : track.artist,
      size: size,
      onTap: () => PhoneApp.of(context).player.playSongs(songs, index, source: 'Recently played'),
    ),
  };
}
