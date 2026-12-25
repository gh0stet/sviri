import 'dart:math';

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../format.dart';
import '../rust/api/library.dart';
import 'phone_app.dart';
import 'phone_theme.dart';

/// Of a song in a list, with the line below it.
const songHeight = 63.0;

/// A song that is played from with a tap.
class SongTile extends StatelessWidget {
  const SongTile({
    super.key,
    required this.track,
    required this.onTap,
    this.onLongPress,
    this.onMore,
    this.selected,
    this.number,
    this.subtitle,
    this.handle,
    this.playing,
    this.trailing,
  });

  final TrackRow track;
  final VoidCallback onTap;
  final VoidCallback? onLongPress;

  /// Null leaves out the button.
  final VoidCallback? onMore;

  /// Null when songs are not being picked.
  final bool? selected;

  /// Shown in place of the cover, for a list in which all covers are the same.
  final int? number;

  /// In place of the artist or the folder. Empty leaves the line out.
  final String? subtitle;

  /// To move the song with.
  final Widget? handle;

  /// Overrides whether this is the current song, for a queue that has it twice.
  final bool? playing;
  final Widget? trailing;

  static (IconData, String)? _place(TrackPlace place) => switch (place) {
    TrackPlace.computer => (Icons.laptop_rounded, 'Only on your computer'),
    TrackPlace.waiting => (Icons.downloading_rounded, 'Waiting to be downloaded'),
    TrackPlace.copying => (Icons.upload_rounded, 'Waiting to be copied to your computer'),
    TrackPlace.here || TrackPlace.both || TrackPlace.downloaded => null,
  };

  @override
  Widget build(BuildContext context) {
    final app = PhoneApp.of(context);
    return ListenableBuilder(
      listenable: app.nowPlaying,
      builder: (context, _) {
        final now = playing ?? app.nowPlaying.trackId == track.id;
        final elsewhere = track.place == TrackPlace.computer || track.place == TrackPlace.waiting;
        // It would not play now.
        final dim = track.unavailable || (elsewhere && !app.nowPlaying.computerThere);
        return _tile(context, now: now, dim: dim);
      },
    );
  }

  Widget _tile(BuildContext context, {required bool now, required bool dim}) {
    final colors = context.colors;
    final muted = colors.onSurfaceVariant;
    final second = subtitle ?? (track.artist.isEmpty ? track.folder : track.artist);
    return Material(
      color: selected ?? false ? context.selected : Colors.transparent,
      child: InkWell(
        onTap: onTap,
        onLongPress: onLongPress,
        child: Container(
          height: songHeight,
          padding: EdgeInsets.only(left: handle == null ? 20 : 4, right: onMore == null ? 20 : 6),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: colors.outlineVariant)),
          ),
          child: Row(
            children: [
              if (selected case final selected?) ...[_Check(selected), const SizedBox(width: 12)],
              ?handle,
              if (number case final number?)
                SizedBox(
                  width: 26,
                  child: now
                      ? Align(
                          alignment: Alignment.centerLeft,
                          child: Icon(Icons.graphic_eq, size: 20, color: colors.primary),
                        )
                      : Text(
                          '$number',
                          maxLines: 1,
                          softWrap: false,
                          overflow: TextOverflow.visible,
                          style: TextStyle(fontSize: 14, color: muted),
                        ),
                )
              else
                Opacity(
                  opacity: dim ? 0.55 : 1,
                  child: Cover(path: track.cover, size: 44, radius: 8),
                ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      track.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: 16,
                        fontWeight: now ? FontWeight.w700 : FontWeight.w500,
                        color: now
                            ? colors.primary
                            : dim
                            ? muted
                            : colors.onSurface,
                      ),
                    ),
                    if (second.isNotEmpty)
                      Text(
                        second,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(fontSize: 13.5, color: muted),
                      ),
                  ],
                ),
              ),
              const SizedBox(width: 10),
              if (_place(track.place) case (final icon, final label)?) ...[
                Icon(icon, size: 18, color: muted, semanticLabel: label),
                const SizedBox(width: 10),
              ],
              trailing ??
                  Text(
                    formatDuration(Duration(milliseconds: track.durationMs)),
                    style: TextStyle(
                      fontSize: 14,
                      color: muted,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
              if (onMore != null)
                IconButton(
                  tooltip: 'Options for ${track.title}',
                  icon: const Icon(Icons.more_horiz),
                  onPressed: onMore,
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// A row while it is dragged to another place.
Widget raisedRow(Widget child, int index, Animation<double> animation) => Builder(
  builder: (context) => Material(
    color: context.colors.surfaceContainerHighest,
    elevation: 6,
    borderRadius: BorderRadius.circular(8),
    child: child,
  ),
);

class _Check extends StatelessWidget {
  const _Check(this.checked);

  final bool checked;

  @override
  Widget build(BuildContext context) => Semantics(
    checked: checked,
    child: Container(
      width: 24,
      height: 24,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: checked ? context.colors.primary : null,
        border: Border.all(
          width: 2,
          color: checked ? context.colors.primary : context.colors.outline,
        ),
      ),
      child: checked ? Icon(Icons.check, size: 16, color: context.colors.onPrimary) : null,
    ),
  );
}

/// The rows of a fixed list of songs, loaded when they come on screen.
class SongRows {
  SongRows(this._library, this.ids);

  static const _pageSize = 64;

  final MusicLibrary _library;
  final Int64List ids;
  final _pages = <int, List<TrackRow>>{};

  int get length => ids.length;

  TrackRow? operator [](int index) {
    final rows = _pages[index ~/ _pageSize] ??= _load(index ~/ _pageSize);
    return rows.elementAtOrNull(index % _pageSize);
  }

  List<TrackRow> _load(int page) {
    final start = page * _pageSize;
    return _library.rows(
      ids: Int64List.sublistView(ids.inner, start, min(start + _pageSize, ids.length)),
    );
  }

  /// All of them. Only for short lists.
  List<TrackRow> get all => [for (var i = 0; i < length; i++) ?this[i]];
}

/// Songs in the middle of a page that scrolls.
class SongSliver extends StatelessWidget {
  const SongSliver({
    super.key,
    required this.rows,
    required this.source,
    this.numbered = false,
    this.subtitle,
    this.playIds,
    this.count,
  });

  final SongRows rows;

  /// What plays when one is tapped is said to be from there.
  final String source;
  final bool numbered;
  final String Function(TrackRow track)? subtitle;

  /// What plays from a tapped song on. The songs themselves if it is null.
  final Int64List? playIds;

  /// How many of them to show.
  final int? count;

  @override
  Widget build(BuildContext context) {
    final app = PhoneApp.of(context);
    return ListenableBuilder(
      listenable: app.selection,
      builder: (context, _) => SliverFixedExtentList.builder(
        itemExtent: songHeight,
        itemCount: min(count ?? rows.length, rows.length),
        itemBuilder: (context, index) {
          final track = rows[index];
          if (track == null) return const SizedBox.shrink();
          final picking = app.selection.active;
          return SongTile(
            key: ValueKey((index, track.id)),
            track: track,
            number: numbered ? index + 1 : null,
            subtitle: subtitle?.call(track) ?? (numbered ? '' : null),
            selected: picking ? app.selection.contains(track.id) : null,
            onTap: () {
              if (picking) return app.selection.toggle(track.id);
              final ids = playIds ?? rows.ids;
              final at = playIds == null ? index : max(ids.inner.indexOf(track.id), 0);
              app.player.playSongs(ids, at, source: source);
            },
            onLongPress: picking ? null : () => app.selection.start(key: track.id),
            onMore: picking ? null : () => app.showSong(track),
          );
        },
      ),
    );
  }
}
