import 'package:material_ui/material_ui.dart';

import 'rust/api/library.dart';
import 'star_rating.dart';

/// One line of [showTrackSheet].
typedef SheetAction = ({IconData icon, String title, VoidCallback run});

/// The stars of a song, and everything that can be done with it.
Future<void> showTrackSheet(
  BuildContext context, {
  required TrackRow track,
  required ValueChanged<int> onRate,
  required List<SheetAction> actions,
}) => showModalBottomSheet<void>(
  context: context,
  showDragHandle: true,
  isScrollControlled: true,
  builder: (_) => _TrackSheet(track: track, onRate: onRate, actions: actions),
);

class _TrackSheet extends StatefulWidget {
  const _TrackSheet({required this.track, required this.onRate, required this.actions});

  final TrackRow track;
  final ValueChanged<int> onRate;
  final List<SheetAction> actions;

  @override
  State<_TrackSheet> createState() => _TrackSheetState();
}

class _TrackSheetState extends State<_TrackSheet> {
  late int _stars = widget.track.rating;

  @override
  Widget build(BuildContext context) => SafeArea(
    child: SingleChildScrollView(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          ListTile(
            title: Text(widget.track.title, maxLines: 2, overflow: TextOverflow.ellipsis),
            subtitle: Text(widget.track.artist, maxLines: 1, overflow: TextOverflow.ellipsis),
          ),
          StarRating(
            stars: _stars,
            size: 40,
            onRate: (stars) {
              setState(() => _stars = stars);
              widget.onRate(stars);
            },
          ),
          const SizedBox(height: 8),
          for (final action in widget.actions)
            ListTile(
              leading: Icon(action.icon),
              title: Text(action.title),
              onTap: () {
                Navigator.pop(context);
                action.run();
              },
            ),
        ],
      ),
    ),
  );
}
