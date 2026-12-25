import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../format.dart';
import '../library_model.dart';
import '../rust/api/library.dart';
import '../star_rating.dart';
import 'desktop_player.dart';
import 'desktop_selection_bar.dart' show selectionBarSpace;
import 'track_selection.dart';

const trackRowHeight = 48.0;

/// Below this width the ratings and play counts are left out.
const _wide = 720.0;

/// The columns, shared by the header and the rows so that they line up.
class _Columns extends StatelessWidget {
  const _Columns({
    this.padding = 28,
    required this.title,
    this.artist,
    this.album,
    required this.rating,
    required this.plays,
    required this.duration,
  });

  /// On both sides.
  final double padding;
  final Widget title;

  /// Null where all songs have the same.
  final Widget? artist;
  final Widget? album;
  final Widget rating;
  final Widget plays;
  final Widget duration;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (_, constraints) => Padding(
      padding: EdgeInsets.symmetric(horizontal: padding),
      child: Row(
        spacing: 16,
        children: [
          Expanded(flex: 5, child: title),
          if (artist case final artist?) Expanded(flex: 3, child: artist),
          if (album case final album?) Expanded(flex: 3, child: album),
          if (constraints.maxWidth + 2 * padding >= _wide) ...[
            SizedBox(width: 90, child: rating),
            SizedBox(
              width: 40,
              child: Align(alignment: Alignment.centerRight, child: plays),
            ),
          ],
          SizedBox(
            width: 56,
            child: Align(alignment: Alignment.centerRight, child: duration),
          ),
        ],
      ),
    ),
  );
}

class TrackTable extends StatelessWidget {
  const TrackTable({
    super.key,
    required this.model,
    required this.player,
    required this.controller,
    required this.selection,
    required this.onSelect,
    required this.onPlay,
    required this.onOrder,
    required this.onMenu,
    required this.onRate,
    required this.onMove,
  });

  final LibraryModel model;
  final DesktopPlayer player;
  final ScrollController controller;
  final TrackSelection selection;

  /// A click on a row.
  final ValueChanged<int> onSelect;
  final ValueChanged<int> onPlay;
  final ValueChanged<TrackOrder> onOrder;

  /// A right click on a row, with its place on the screen.
  final void Function(int index, Offset position) onMenu;
  final void Function(int index, int stars) onRate;

  /// A row of a playlist was dragged in front of the row at `to`.
  final void Function(int index, int to) onMove;

  @override
  Widget build(BuildContext context) => Column(
    children: [
      SizedBox(height: 36, child: _header()),
      const Divider(height: 1, indent: 18, endIndent: 18),
      Expanded(
        child: Scrollbar(
          controller: controller,
          thumbVisibility: true,
          child: ScrollConfiguration(
            behavior: ScrollConfiguration.of(context).copyWith(scrollbars: false),
            // Only the current track and the play button depend on the player, so a new position
            // does not get here.
            child: ListenableBuilder(
              listenable: player,
              builder: (context, _) => model.arrangeable
                  ? ReorderableListView.builder(
                      scrollController: controller,
                      buildDefaultDragHandles: false,
                      itemExtent: trackRowHeight,
                      itemCount: model.length,
                      padding: const EdgeInsets.only(bottom: selectionBarSpace),
                      // `to` is the place after the row was taken out.
                      onReorderItem: (from, to) => onMove(from, to >= from ? to + 1 : to),
                      itemBuilder: _row,
                    )
                  : ListView.builder(
                      controller: controller,
                      itemExtent: trackRowHeight,
                      itemCount: model.length,
                      padding: const EdgeInsets.only(bottom: selectionBarSpace),
                      itemBuilder: _row,
                    ),
            ),
          ),
        ),
      ),
    ],
  );

  bool get _inAlbum => model.query.isEmpty && model.opened?.album != null;

  /// A collection by many artists says who each song is by.
  bool get _showsArtist =>
      model.query.isNotEmpty ||
      model.opened == null ||
      (_inAlbum && model.opened!.album!.artist == null);

  Widget _row(BuildContext context, int index) {
    final key = model.keys[index];
    final track = model.row(index);
    if (track == null) return SizedBox.shrink(key: ValueKey(key));
    return TrackTableRow(
      key: ValueKey(key),
      track: track,
      selected: selection.containsKey(key),
      current: track.id == player.track?.id,
      dragIndex: model.arrangeable ? index : null,
      number: _inAlbum ? index + 1 : null,
      showArtist: _showsArtist,
      onSelect: () => onSelect(index),
      onPlay: () => onPlay(index),
      onMenu: (position) => onMenu(index, position),
      onRate: (stars) => onRate(index, stars),
    );
  }

  Widget _header() {
    // Search results are sorted by how well they match, and albums and playlists have their own
    // order.
    final sortable = model.query.isEmpty && model.opened == null && model.view == LibraryView.songs;
    Widget column(String label, TrackOrder order) => _HeaderCell(
      label: label,
      sorted: sortable && model.order == order,
      onTap: sortable ? () => onOrder(order) : null,
    );
    return _Columns(
      title: column('Title', TrackOrder.title),
      artist: _showsArtist ? column('Artist', TrackOrder.artist) : null,
      album: _inAlbum ? null : column('Album', TrackOrder.album),
      rating: const _HeaderCell(label: 'Rating'),
      plays: const _HeaderCell(label: 'Plays'),
      duration: const _HeaderCell(label: 'Length'),
    );
  }
}

class _HeaderCell extends StatelessWidget {
  const _HeaderCell({required this.label, this.sorted = false, this.onTap});

  final String label;
  final bool sorted;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.labelMedium!;
    return InkWell(
      canRequestFocus: false,
      onTap: onTap,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Flexible(
            child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: sorted ? style.copyWith(fontWeight: FontWeight.bold) : style,
            ),
          ),
          if (sorted) const Icon(Icons.arrow_drop_down, size: 18),
        ],
      ),
    );
  }
}

/// One song in the columns of the table.
class TrackTableRow extends StatefulWidget {
  const TrackTableRow({
    super.key,
    required this.track,
    required this.selected,
    required this.current,
    required this.onSelect,
    required this.onPlay,
    required this.onMenu,
    required this.onRate,
    required this.dragIndex,
    this.number,
    this.showArtist = true,
  });

  final TrackRow track;
  final bool selected;

  /// The number of the row if it can be dragged to another place.
  final int? dragIndex;

  /// Takes the place of the cover and the album, inside an album.
  final int? number;
  final bool showArtist;

  /// The player is on this track.
  final bool current;
  final VoidCallback onSelect;
  final VoidCallback onPlay;
  final ValueChanged<Offset> onMenu;
  final ValueChanged<int> onRate;

  @override
  State<TrackTableRow> createState() => _TrackTableRowState();
}

class _TrackTableRowState extends State<TrackTableRow> {
  static const _doubleClick = Duration(milliseconds: 500);

  final _sinceClick = Stopwatch();
  bool _hovered = false;

  /// Selects at once. `onDoubleTap` would hold back every click to see if a second one comes.
  void _click() {
    final isSecond = _sinceClick.isRunning && _sinceClick.elapsed < _doubleClick;
    _sinceClick.reset();
    // Ctrl and Shift change the selection, however fast they are clicked.
    final keys = HardwareKeyboard.instance;
    if (isSecond && !keys.isControlPressed && !keys.isShiftPressed) {
      _sinceClick.stop();
      widget.onPlay();
    } else {
      _sinceClick.start();
      widget.onSelect();
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.colorScheme;
    final track = widget.track;
    final secondary = theme.textTheme.bodyMedium!.copyWith(color: colors.onSurfaceVariant);
    Widget text(String value, TextStyle style) =>
        Text(value, maxLines: 1, overflow: TextOverflow.ellipsis, style: style);
    final artist = songBy(track);
    return Container(
      margin: const EdgeInsets.symmetric(horizontal: 18),
      decoration: BoxDecoration(
        color: widget.selected ? colors.secondaryContainer : null,
        border: Border(bottom: BorderSide(color: colors.outlineVariant)),
      ),
      child: Material(
        type: MaterialType.transparency,
        child: InkWell(
          canRequestFocus: false,
          onTap: _click,
          onSecondaryTapUp: (details) => widget.onMenu(details.globalPosition),
          onHover: (hovered) => setState(() => _hovered = hovered),
          child: _Dimmed(
            dimmed: track.unavailable,
            child: _Columns(
              padding: 10,
              title: Row(
                spacing: 12,
                children: [
                  if (widget.dragIndex case final index?)
                    ReorderableDragStartListener(
                      index: index,
                      child: MouseRegion(
                        cursor: SystemMouseCursors.grab,
                        child: Icon(Icons.drag_indicator, size: 18, color: colors.outline),
                      ),
                    ),
                  Stack(
                    alignment: Alignment.center,
                    children: [
                      if (widget.number case final number?)
                        SizedBox.square(
                          dimension: 36,
                          child: Center(
                            child: _hovered || widget.current
                                ? null
                                : Text('$number', style: secondary),
                          ),
                        )
                      else
                        Cover(path: track.cover, size: 36),
                      if (_hovered)
                        Tooltip(
                          message: 'Play',
                          child: InkWell(
                            canRequestFocus: false,
                            onTap: widget.onPlay,
                            child: _OnCover(Icons.play_arrow, bare: widget.number != null),
                          ),
                        )
                      else if (widget.current)
                        _OnCover(Icons.graphic_eq, bare: widget.number != null),
                    ],
                  ),
                  Expanded(
                    child: text(
                      track.title,
                      widget.current
                          ? theme.textTheme.bodyMedium!.copyWith(
                              color: colors.primary,
                              fontWeight: FontWeight.bold,
                            )
                          : theme.textTheme.bodyMedium!.copyWith(fontWeight: FontWeight.w500),
                    ),
                  ),
                ],
              ),
              artist: !widget.showArtist
                  ? null
                  : track.artist.isNotEmpty || artist.isEmpty
                  ? text(artist, secondary)
                  : Row(
                      spacing: 6,
                      children: [
                        Icon(Icons.folder_outlined, size: 15, color: secondary.color),
                        Expanded(child: text(artist, secondary)),
                      ],
                    ),
              album: widget.number != null ? null : text(track.album, secondary),
              rating: StarRating(
                stars: track.rating,
                showEmpty: _hovered || widget.selected,
                onRate: widget.onRate,
              ),
              plays: Text(track.playCount == 0 ? '' : '${track.playCount}', style: secondary),
              duration: Text(
                formatDuration(Duration(milliseconds: track.durationMs)),
                style: secondary,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// A song whose disk is unplugged.
class _Dimmed extends StatelessWidget {
  const _Dimmed({required this.dimmed, required this.child});

  final bool dimmed;
  final Widget child;

  @override
  Widget build(BuildContext context) => dimmed
      ? Tooltip(
          message: 'The drive with this song is not connected',
          waitDuration: const Duration(milliseconds: 500),
          child: Opacity(opacity: 0.45, child: child),
        )
      : child;
}

/// An icon on top of a row's cover, readable on any picture.
class _OnCover extends StatelessWidget {
  const _OnCover(this.icon, {required this.bare});

  final IconData icon;

  /// There is no cover below it.
  final bool bare;

  @override
  Widget build(BuildContext context) => SizedBox.square(
    dimension: 36,
    child: DecoratedBox(
      decoration: BoxDecoration(
        color: bare ? null : Colors.black54,
        borderRadius: const BorderRadius.all(Radius.circular(6)),
      ),
      child: Icon(
        icon,
        size: 22,
        color: bare ? Theme.of(context).colorScheme.primary : Colors.white,
      ),
    ),
  );
}
