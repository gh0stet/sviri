import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../rust/api/playlists.dart';
import 'phone_app.dart';
import 'phone_theme.dart';

/// The songs of a playlist, as far as a list of playlists shows them.
typedef PlaylistSummary = ({int count, List<String> covers});

Future<PlaylistSummary> playlistSummary(PhoneApp app, Int64List ids) async {
  final covers = <String>{};
  // Four different ones are enough. A very long playlist with few covers is not read to its end.
  for (var start = 0; start < ids.length && start < 64 && covers.length < 4; start += 16) {
    final rows = app.library.rows(ids: Int64List.fromList([...ids.inner.skip(start).take(16)]));
    covers.addAll(rows.map((row) => row.cover).nonNulls);
  }
  return (count: ids.length, covers: [...covers.take(4)]);
}

/// The covers of the first songs, or a sign for a playlist that has none.
class PlaylistCover extends StatelessWidget {
  const PlaylistCover({
    super.key,
    required this.playlist,
    required this.summary,
    required this.size,
    this.radius,
  });

  final Playlist playlist;
  final PlaylistSummary? summary;
  final double size;
  final double? radius;

  @override
  Widget build(BuildContext context) {
    final covers = summary?.covers ?? const [];
    final radius = this.radius ?? size / 6;
    if (playlist.smart && size < 100 || covers.isEmpty) {
      return Container(
        width: size,
        height: size,
        decoration: BoxDecoration(
          color: context.quietButton,
          borderRadius: BorderRadius.circular(radius),
        ),
        child: Icon(
          playlist.smart ? Icons.auto_awesome_outlined : Icons.queue_music,
          size: size * 0.45,
          color: context.colors.primary,
        ),
      );
    }
    if (covers.length < 4) return Cover(path: covers.first, size: size, radius: radius);
    return ClipRRect(
      borderRadius: BorderRadius.circular(radius),
      child: SizedBox.square(
        dimension: size,
        child: GridView.count(
          crossAxisCount: 2,
          padding: EdgeInsets.zero,
          physics: const NeverScrollableScrollPhysics(),
          children: [for (final cover in covers) Cover(path: cover, size: size / 2, radius: 0)],
        ),
      ),
    );
  }
}
