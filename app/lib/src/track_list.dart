import 'package:material_ui/material_ui.dart';

import 'cover.dart';
import 'format.dart';
import 'library_model.dart';
import 'rust/api/library.dart';

const _rowHeight = 64.0;

class TrackList extends StatelessWidget {
  const TrackList({
    super.key,
    required this.model,
    required this.controller,
    required this.onTap,
    this.onLongPress,
    this.onMove,
    this.isSelected,
  });

  final LibraryModel model;
  final ScrollController controller;
  final void Function(int index) onTap;
  final void Function(int index)? onLongPress;

  /// Moves a row in front of the one at `to`. Adds handles to drag the rows with.
  final void Function(int index, int to)? onMove;

  /// Set while songs are being picked.
  final bool Function(int index)? isSelected;

  Widget _row(BuildContext context, int index) {
    // The same song can be in a playlist twice.
    final key = ValueKey(model.keys[index]);
    final track = model.row(index);
    if (track == null) return SizedBox(key: key);
    return _TrackTile(
      key: key,
      track: track,
      selected: isSelected?.call(index),
      onTap: () => onTap(index),
      onLongPress: onLongPress == null ? null : () => onLongPress!(index),
      handle: onMove == null || isSelected != null
          ? null
          : ReorderableDragStartListener(
              index: index,
              child: const Padding(
                padding: EdgeInsets.symmetric(horizontal: 8, vertical: 12),
                child: Icon(Icons.drag_handle, semanticLabel: 'Move'),
              ),
            ),
    );
  }

  @override
  Widget build(BuildContext context) => Stack(
    children: [
      if (onMove case final onMove?)
        ReorderableListView.builder(
          scrollController: controller,
          itemExtent: _rowHeight,
          itemCount: model.length,
          buildDefaultDragHandles: false,
          // `to` counts without the moved row.
          onReorderItem: (index, to) => onMove(index, to < index ? to : to + 1),
          itemBuilder: _row,
        )
      else
        ListView.builder(
          controller: controller,
          itemExtent: _rowHeight,
          itemCount: model.length,
          itemBuilder: _row,
        ),
      Positioned.fill(
        left: null,
        child: _FastScroller(model: model, controller: controller),
      ),
    ],
  );
}

class _TrackTile extends StatelessWidget {
  const _TrackTile({
    super.key,
    required this.track,
    required this.onTap,
    this.onLongPress,
    this.selected,
    this.handle,
  });

  final TrackRow track;
  final VoidCallback onTap;
  final VoidCallback? onLongPress;

  /// Null when songs are not being picked.
  final bool? selected;
  final Widget? handle;

  static (IconData, String)? _place(TrackPlace place) => switch (place) {
    TrackPlace.here => null,
    TrackPlace.copying => (Icons.upload, 'Waiting to be copied to your computer'),
    TrackPlace.both => (Icons.devices, 'Also on your computer'),
    TrackPlace.computer => (Icons.computer, 'On your computer'),
    TrackPlace.waiting => (Icons.downloading, 'Waiting to be downloaded'),
    TrackPlace.downloaded => (Icons.download_done, 'Downloaded'),
  };

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final secondary = theme.textTheme.bodySmall!.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final byline = [track.artist, track.album].where((s) => s.isNotEmpty).join(' · ');
    return InkWell(
      onTap: onTap,
      onLongPress: onLongPress,
      child: Padding(
        padding: const EdgeInsets.only(left: 16, right: 28),
        child: Row(
          children: [
            if (selected case final selected?) ...[
              IgnorePointer(
                child: Checkbox(value: selected, onChanged: (_) {}),
              ),
              const SizedBox(width: 4),
            ],
            Cover(path: track.cover, size: 48),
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
                    style: theme.textTheme.bodyLarge,
                  ),
                  Text(byline, maxLines: 1, overflow: TextOverflow.ellipsis, style: secondary),
                ],
              ),
            ),
            const SizedBox(width: 12),
            if (_place(track.place) case (final icon, final label)?) ...[
              Icon(icon, size: 16, color: secondary.color, semanticLabel: label),
              const SizedBox(width: 6),
            ],
            Column(
              mainAxisAlignment: MainAxisAlignment.center,
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                Text(formatDuration(Duration(milliseconds: track.durationMs)), style: secondary),
                if (track.rating > 0)
                  Text(
                    '${track.rating}★',
                    style: secondary,
                    semanticsLabel: '${track.rating} of 5 stars',
                  ),
              ],
            ),
            ?handle,
          ],
        ),
      ),
    );
  }
}

/// Drag handle on the right edge. Shows the first letter of the track it is on.
class _FastScroller extends StatefulWidget {
  const _FastScroller({required this.model, required this.controller});

  final LibraryModel model;
  final ScrollController controller;

  @override
  State<_FastScroller> createState() => _FastScrollerState();
}

class _FastScrollerState extends State<_FastScroller> {
  static const _handleHeight = 48.0;
  bool _dragging = false;

  void _drag(double y, double height) {
    final position = widget.controller.position;
    final fraction = ((y - _handleHeight / 2) / (height - _handleHeight)).clamp(0.0, 1.0);
    widget.controller.jumpTo(fraction * position.maxScrollExtent);
  }

  String _letter(double offset) {
    if (widget.model.length == 0) return '';
    final index = (offset / _rowHeight).round().clamp(0, widget.model.length - 1);
    final track = widget.model.row(index);
    final text = switch (widget.model.order) {
      TrackOrder.artist => track?.artist,
      TrackOrder.album => track?.album,
      _ => track?.title,
    };
    return text == null || text.isEmpty ? '' : text.characters.first.toUpperCase();
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) => ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final controller = widget.controller;
        if (!controller.hasClients || !controller.position.hasContentDimensions) {
          return const SizedBox.shrink();
        }
        final position = controller.position;
        // Not worth a handle for less than a few screens.
        if (position.maxScrollExtent < constraints.maxHeight * 3) return const SizedBox.shrink();
        final colors = Theme.of(context).colorScheme;
        final fraction = (position.pixels / position.maxScrollExtent).clamp(0.0, 1.0);
        final top = fraction * (constraints.maxHeight - _handleHeight);
        return SizedBox(
          width: 120,
          child: Stack(
            children: [
              if (_dragging)
                Positioned(
                  top: top,
                  right: 40,
                  child: Container(
                    width: _handleHeight,
                    height: _handleHeight,
                    alignment: Alignment.center,
                    decoration: BoxDecoration(color: colors.primary, shape: BoxShape.circle),
                    child: Text(
                      _letter(position.pixels),
                      style: Theme.of(context).textTheme.titleLarge!
                          .copyWith(color: colors.onPrimary),
                    ),
                  ),
                ),
              Positioned(
                top: 0,
                bottom: 0,
                right: 0,
                width: 24,
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onVerticalDragStart: (d) {
                    setState(() => _dragging = true);
                    _drag(d.localPosition.dy, constraints.maxHeight);
                  },
                  onVerticalDragUpdate: (d) => _drag(d.localPosition.dy, constraints.maxHeight),
                  onVerticalDragEnd: (_) => setState(() => _dragging = false),
                  onVerticalDragCancel: () => setState(() => _dragging = false),
                ),
              ),
              Positioned(
                top: top,
                right: 4,
                child: IgnorePointer(
                  child: Container(
                    width: _dragging ? 8 : 5,
                    height: _handleHeight,
                    decoration: BoxDecoration(
                      color: _dragging ? colors.primary : colors.outline,
                      borderRadius: BorderRadius.circular(4),
                    ),
                  ),
                ),
              ),
            ],
          ),
        );
      },
    ),
  );
}
