import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import '../rust/api/library.dart';
import '../rust/api/playlists.dart';
import '../settings.dart';
import 'phone_app.dart';
import 'playlist_cover.dart';

/// When each playlist was last played from. The library only knows that of songs.
class PlaylistPlays {
  const PlaylistPlays(this._settings);

  /// `id:milliseconds`, with spaces between them.
  static const _setting = Setting('playlistPlays', '');
  static const _kept = 50;

  final Settings _settings;

  Map<int, int> get times => {
    for (final entry in _settings.get(_setting).split(' '))
      if (entry.split(':') case [final id, final at]) ?int.tryParse(id): ?int.tryParse(at),
  };

  /// Changes with every play from a playlist.
  String get last => _settings.get(_setting);

  void played(int playlist) {
    final latest = {...times, playlist: DateTime.now().millisecondsSinceEpoch}.entries.toList()
      ..sort((a, b) => b.value - a.value);
    final entries = latest.take(_kept).map((entry) => '${entry.key}:${entry.value}');
    _settings.set(_setting, entries.join(' '));
  }
}

sealed class RecentItem {
  const RecentItem();
}

class RecentPlaylist extends RecentItem {
  const RecentPlaylist(this.playlist, this.summary);

  final Playlist playlist;
  final PlaylistSummary summary;
}

class RecentTrack extends RecentItem {
  const RecentTrack(this.track, this.index);

  final TrackRow track;

  /// Its place among the recent songs.
  final int index;
}

/// Songs and playlists together, the latest first.
typedef Recents = ({List<RecentItem> items, Int64List songs});

Future<Recents> readRecents(PhoneApp app, {required int limit}) async {
  final songs = await app.library.recentSongs(limit: limit);
  final ids = Int64List.fromList([for (final song in songs) song.track]);
  final times = app.player.playlistPlays.times;
  final found = <(int, RecentItem)>[
    for (final (index, track) in app.library.rows(ids: ids).indexed)
      (songs[index].playedAt, RecentTrack(track, index)),
    for (final playlist in await app.library.playlists())
      if (times[playlist.id] case final at?)
        (
          at,
          RecentPlaylist(
            playlist,
            await playlistSummary(app, await app.library.playlistTracks(playlist: playlist.id)),
          ),
        ),
  ]..sort((a, b) => b.$1 - a.$1);
  return (items: [for (final (_, item) in found.take(limit)) item], songs: ids);
}
