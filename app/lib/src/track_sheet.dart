import 'package:material_ui/material_ui.dart';

import 'cover.dart';
import 'motion.dart';
import 'phone/phone_theme.dart';
import 'rust/api/library.dart';
import 'star_rating.dart';

/// One line of [showTrackSheet].
typedef SheetAction = ({IconData icon, String title, VoidCallback run});

/// The stars of a song, and everything that can be done with it.
Future<void> showTrackSheet(
  BuildContext context, {
  required TrackRow track,
  required ValueChanged<int> onRate,
  required List<SheetAction> buttons,
  required List<SheetAction> actions,
  String? note,
}) => showModalBottomSheet<void>(
  sheetAnimationStyle: context.sheetMotion,
  context: context,
  useRootNavigator: true,
  showDragHandle: true,
  isScrollControlled: true,
  useSafeArea: true,
  builder: (_) =>
      _TrackSheet(track: track, onRate: onRate, buttons: buttons, actions: actions, note: note),
);

class _TrackSheet extends StatefulWidget {
  const _TrackSheet({
    required this.track,
    required this.onRate,
    required this.buttons,
    required this.actions,
    required this.note,
  });

  final TrackRow track;
  final ValueChanged<int> onRate;

  /// What is used most.
  final List<SheetAction> buttons;
  final List<SheetAction> actions;

  /// Something to know about the buttons.
  final String? note;

  @override
  State<_TrackSheet> createState() => _TrackSheetState();
}

class _TrackSheetState extends State<_TrackSheet> {
  late int _stars = widget.track.rating;

  void _run(SheetAction action) {
    Navigator.pop(context);
    action.run();
  }

  @override
  Widget build(BuildContext context) {
    final track = widget.track;
    final muted = context.colors.onSurfaceVariant;
    final byline = [
      track.artist.isEmpty ? track.folder : track.artist,
      track.album,
    ].where((text) => text.isNotEmpty).join(' · ');
    return SafeArea(
      child: SingleChildScrollView(
        padding: const EdgeInsets.only(bottom: 12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 0, 20, 14),
              child: Row(
                spacing: 14,
                children: [
                  Cover(path: track.cover, size: 56, radius: 10),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      spacing: 2,
                      children: [
                        Text(
                          track.title,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(fontSize: 19, fontWeight: FontWeight.w700),
                        ),
                        if (byline.isNotEmpty)
                          Text(
                            byline,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(fontSize: 14.5, color: muted),
                          ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
            Container(
              height: 56,
              margin: const EdgeInsets.symmetric(horizontal: 20),
              padding: const EdgeInsets.only(left: 20, right: 12),
              decoration: BoxDecoration(
                color: context.notice,
                borderRadius: BorderRadius.circular(14),
              ),
              child: Row(
                children: [
                  const Expanded(
                    child: Text(
                      'Rating',
                      style: TextStyle(fontSize: 16, fontWeight: FontWeight.w600),
                    ),
                  ),
                  StarRating(
                    stars: _stars,
                    size: 36,
                    onRate: (stars) {
                      setState(() => _stars = stars);
                      widget.onRate(stars);
                    },
                  ),
                ],
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 10, 20, 0),
              child: Row(
                spacing: 10,
                children: [for (final button in widget.buttons) Expanded(child: _button(button))],
              ),
            ),
            if (widget.note case final note?)
              Padding(
                padding: const EdgeInsets.fromLTRB(20, 10, 20, 0),
                child: Text(note, style: TextStyle(fontSize: 14, color: muted)),
              ),
            const SizedBox(height: 8),
            for (final action in widget.actions)
              ListTile(
                minTileHeight: 50,
                contentPadding: const EdgeInsets.symmetric(horizontal: 24),
                horizontalTitleGap: 20,
                leading: Icon(action.icon, color: context.colors.primary),
                title: Text(
                  action.title,
                  style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w500),
                ),
                onTap: () => _run(action),
              ),
          ],
        ),
      ),
    );
  }

  Widget _button(SheetAction button) => Material(
    color: context.quietButton,
    borderRadius: BorderRadius.circular(14),
    clipBehavior: Clip.antiAlias,
    child: InkWell(
      onTap: () => _run(button),
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 74),
        child: Column(
          mainAxisAlignment: MainAxisAlignment.center,
          spacing: 5,
          children: [
            Icon(button.icon, color: context.colors.primary),
            Text(
              button.title,
              textAlign: TextAlign.center,
              style: TextStyle(
                fontSize: 14,
                fontWeight: FontWeight.w600,
                color: context.colors.primary,
              ),
            ),
          ],
        ),
      ),
    ),
  );
}
