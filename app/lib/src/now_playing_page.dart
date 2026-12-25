import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import 'computer_controls.dart';
import 'cover.dart';
import 'feedback.dart';
import 'library_model.dart';
import 'lyrics_view.dart';
import 'phone_player.dart';
import 'player.dart';
import 'player_bar.dart';
import 'seek_bar.dart';
import 'star_rating.dart';

/// The current song of the phone app, with its rating and lyrics.
class NowPlayingPage extends StatelessWidget {
  const NowPlayingPage({super.key, required this.model, required this.player});

  final LibraryModel model;
  final PhonePlayer player;

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: const Text('Now playing')),
    body: SafeArea(
      child: Column(
        children: [
          ListenableBuilder(
            listenable: Listenable.merge([model, player]),
            builder: (context, _) => _Song(model: model, player: player),
          ),
          const Divider(height: 1),
          Expanded(
            child: LyricsView(model: model, player: player),
          ),
          const Divider(height: 1),
          SeekBar(player: player),
          ComputerModes(
            player: player,
            child: PlayerButtons(player: player),
          ),
          ComputerVolume(player: player),
          OutputButton(player: player),
        ],
      ),
    ),
  );
}

class _Song extends StatelessWidget {
  const _Song({required this.model, required this.player});

  final LibraryModel model;
  final Player player;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final stars = model.ratingOf(player.trackId);
    return Padding(
      padding: const EdgeInsets.all(16),
      child: Row(
        spacing: 16,
        children: [
          Cover(path: player.cover, size: 96),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  player.title ?? '',
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: text.titleMedium,
                ),
                Text(
                  player.error ?? player.artist ?? '',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: text.bodyMedium,
                ),
                if (stars != null)
                  StarRating(
                    stars: stars,
                    size: 36,
                    onRate: (stars) => attempt(
                      context,
                      'save the rating',
                      () => model.rate(Int64List.fromList([player.trackId!]), stars),
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
