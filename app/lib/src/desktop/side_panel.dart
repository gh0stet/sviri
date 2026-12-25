import 'package:material_ui/material_ui.dart';

import '../library_model.dart';
import '../lyrics_view.dart';
import '../theme.dart';
import 'desktop_player.dart';
import 'queue_panel.dart';

enum SidePanelTab { queue, lyrics }

/// The queue or the lyrics, to the right of the current song.
class SidePanel extends StatelessWidget {
  const SidePanel({
    super.key,
    required this.model,
    required this.player,
    required this.tab,
    required this.onTab,
    required this.onClose,
    required this.onEditLyrics,
  });

  final LibraryModel model;
  final DesktopPlayer player;
  final SidePanelTab tab;
  final ValueChanged<SidePanelTab> onTab;
  final VoidCallback onClose;

  /// Opens the tag editor for the lyrics of a track.
  final ValueChanged<int> onEditLyrics;

  @override
  Widget build(BuildContext context) => Material(
    color: SviriColors.of(context).panel,
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(14, 14, 10, 0),
          child: Row(
            spacing: 4,
            children: [
              PanelTabs(tab: tab, onTab: onTab),
              const Spacer(),
              if (tab == SidePanelTab.lyrics)
                LyricsEditButton(player: player, onEdit: onEditLyrics),
              IconButton(
                tooltip: 'Close',
                iconSize: 20,
                icon: const Icon(Icons.close),
                onPressed: onClose,
              ),
            ],
          ),
        ),
        Expanded(
          child: switch (tab) {
            SidePanelTab.queue => QueuePanel(model: model, player: player),
            SidePanelTab.lyrics => LyricsPanel(model: model, player: player),
          },
        ),
      ],
    ),
  );
}

class PanelTabs extends StatelessWidget {
  const PanelTabs({super.key, required this.tab, required this.onTab});

  /// Null when neither is open.
  final SidePanelTab? tab;
  final ValueChanged<SidePanelTab> onTab;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    Widget button(SidePanelTab which, String label) => Semantics(
      selected: tab == which,
      child: TextButton(
        style: TextButton.styleFrom(
          backgroundColor: tab == which ? colors.surfaceContainerHighest : null,
          foregroundColor: tab == which ? colors.primary : colors.onSurfaceVariant,
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
          textStyle: Theme.of(context).textTheme.titleSmall!.copyWith(fontWeight: FontWeight.w600),
        ),
        onPressed: () => onTab(which),
        child: Text(label),
      ),
    );
    return Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 4,
      children: [button(SidePanelTab.queue, 'Up next'), button(SidePanelTab.lyrics, 'Lyrics')],
    );
  }
}

class LyricsEditButton extends StatelessWidget {
  const LyricsEditButton({super.key, required this.player, required this.onEdit});

  final DesktopPlayer player;
  final ValueChanged<int> onEdit;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (_, _) => switch (player.trackId) {
      null => const SizedBox.shrink(),
      final track => IconButton(
        tooltip: 'Edit the lyrics',
        iconSize: 18,
        icon: const Icon(Icons.edit_outlined),
        onPressed: () => onEdit(track),
      ),
    },
  );
}

/// The lyrics of the current track.
class LyricsPanel extends StatelessWidget {
  const LyricsPanel({super.key, required this.model, required this.player});

  final LibraryModel model;
  final DesktopPlayer player;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(8, 8, 8, 0),
    child: LyricsView(model: model, player: player),
  );
}
