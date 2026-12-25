import 'package:material_ui/material_ui.dart';

import 'phone/only_there.dart';
import 'phone/phone_theme.dart';
import 'phone_player.dart';
import 'rust/api/sync.dart';
import 'theme.dart';

/// Lets the user choose between the computer and this phone.
Future<void> showOutputSheet(BuildContext context, PhonePlayer player) =>
    showModalBottomSheet<void>(
      context: context,
      useRootNavigator: true,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (context) => SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(14, 0, 14, 20),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  const SizedBox(width: 10),
                  Expanded(
                    child: Semantics(
                      header: true,
                      child: const Text(
                        'Play on',
                        style: TextStyle(fontSize: 24, fontWeight: FontWeight.w800),
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: 'Close',
                    icon: const Icon(Icons.close),
                    onPressed: () => Navigator.pop(context),
                  ),
                ],
              ),
              const SizedBox(height: 10),
              OutputChoice(player: player, onPicked: () => Navigator.pop(context)),
            ],
          ),
        ),
      ),
    );

/// Where songs play that the user taps. The picked device has its volume with it.
class OutputChoice extends StatelessWidget {
  const OutputChoice({super.key, required this.player, this.onPicked});

  final PhonePlayer player;
  final VoidCallback? onPicked;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      final onComputer = player.computerPicked;
      final name = player.computerName;
      final title = name[0].toUpperCase() + name.substring(1);
      final there = player.computer;
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 12,
        children: [
          _Device(
            icon: Icons.laptop_rounded,
            title: title,
            text: switch (player.computerLink) {
              ComputerLink.connected when there != null && there.playing =>
                'Playing ${there.song!.title}',
              ComputerLink.connected => 'This phone is the remote control',
              ComputerLink.searching ||
              ComputerLink.off => 'Out of reach. Until it is there, songs on this phone play here.',
              ComputerLink.tooOld => 'Update Sviri on that computer first',
            },
            picked: onComputer,
            playing: there?.playing ?? false,
            onPick: () {
              player.pickComputer();
              onPicked?.call();
            },
            volume: there == null ? null : player,
          ),
          _Device(
            icon: Icons.smartphone_rounded,
            title: 'This phone',
            text: !onComputer
                ? 'Plays the songs that are on this phone'
                : there != null && there.playing
                ? 'The music goes on here, if the song is on this phone'
                : 'Only songs that are on this phone',
            picked: !onComputer,
            playing: !onComputer && player.here.playing,
            onPick: () async {
              final navigator = Navigator.of(context, rootNavigator: true);
              final problem = await player.pickHere();
              onPicked?.call();
              if (problem != null && navigator.mounted) {
                await showOnlyThere(navigator.context, player, problem);
              }
            },
            volume: onComputer || there != null ? null : player,
          ),
        ],
      );
    },
  );
}

class _Device extends StatelessWidget {
  const _Device({
    required this.icon,
    required this.title,
    required this.text,
    required this.picked,
    required this.playing,
    required this.onPick,
    required this.volume,
  });

  final IconData icon;
  final String title;
  final String text;
  final bool picked;
  final bool playing;
  final VoidCallback onPick;

  /// The player whose volume belongs here, or null.
  final PhonePlayer? volume;

  @override
  Widget build(BuildContext context) {
    final accent = picked ? SviriColors.peach : context.colors.primary;
    return Semantics(
      selected: picked,
      button: !picked,
      child: Material(
        color: picked ? SviriColors.burgundy : context.quietButton,
        borderRadius: BorderRadius.circular(18),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: picked ? null : onPick,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(20, 16, 20, 14),
            child: Column(
              children: [
                Row(
                  children: [
                    Icon(icon, size: 28, color: accent),
                    const SizedBox(width: 18),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        spacing: 2,
                        children: [
                          Text(
                            title,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: 18,
                              fontWeight: FontWeight.w700,
                              color: picked ? onBurgundy : null,
                            ),
                          ),
                          Text(
                            text,
                            style: TextStyle(
                              fontSize: 14,
                              color: picked ? SviriColors.peach : context.colors.onSurfaceVariant,
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (playing)
                      Icon(Icons.graphic_eq, color: accent, semanticLabel: 'Playing')
                    else if (picked)
                      Icon(Icons.check, color: accent),
                  ],
                ),
                if (volume case final player?) VolumeSlider(player: player),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Says where the music plays, which opens the choice, and has the volume there.
class OutputBar extends StatelessWidget {
  const OutputBar({super.key, required this.player});

  final PhonePlayer player;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      final there = player.computer != null;
      final name = there ? player.computerName : 'This phone';
      return Container(
        height: 60,
        decoration: BoxDecoration(color: SviriColors.deep, borderRadius: BorderRadius.circular(16)),
        child: Row(
          children: [
            Expanded(
              child: Material(
                type: MaterialType.transparency,
                child: InkWell(
                  borderRadius: BorderRadius.circular(16),
                  onTap: () => showOutputSheet(context, player),
                  child: Padding(
                    padding: const EdgeInsets.only(left: 18),
                    child: Row(
                      children: [
                        Icon(
                          there ? Icons.laptop_rounded : Icons.smartphone_rounded,
                          size: 22,
                          color: SviriColors.peach,
                        ),
                        const SizedBox(width: 12),
                        Flexible(
                          child: Column(
                            mainAxisAlignment: MainAxisAlignment.center,
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              const Text(
                                'Playing on',
                                style: TextStyle(fontSize: 13, color: onBurgundyMuted),
                              ),
                              Text(
                                name,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  fontSize: 15,
                                  fontWeight: FontWeight.w700,
                                  color: onBurgundy,
                                ),
                              ),
                            ],
                          ),
                        ),
                        const Icon(Icons.expand_more, size: 20, color: onBurgundy),
                      ],
                    ),
                  ),
                ),
              ),
            ),
            Container(
              width: 1,
              height: 28,
              margin: const EdgeInsets.only(left: 10, right: 14),
              color: SviriColors.sideLine,
            ),
            Expanded(
              child: Padding(
                padding: const EdgeInsets.only(right: 12),
                child: VolumeSlider(player: player),
              ),
            ),
          ],
        ),
      );
    },
  );
}

/// The volume of the device that plays, on burgundy.
class VolumeSlider extends StatefulWidget {
  const VolumeSlider({super.key, required this.player});

  final PhonePlayer player;

  @override
  State<VolumeSlider> createState() => _VolumeSliderState();
}

class _VolumeSliderState extends State<VolumeSlider> {
  /// The Wi-Fi does not need to hear about every pixel.
  static const _sendEvery = Duration(milliseconds: 80);

  double? _dragged;
  final _sinceSent = Stopwatch()..start();

  void _drag(double volume) {
    setState(() => _dragged = volume);
    if (_sinceSent.elapsed < _sendEvery) return;
    _sinceSent.reset();
    widget.player.setVolume(volume);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.player,
    builder: (context, _) {
      final volume = _dragged ?? widget.player.volume;
      final device = widget.player.computer == null ? 'this phone' : 'the computer';
      return Row(
        children: [
          Icon(
            volume == 0 ? Icons.volume_off_outlined : Icons.volume_up_outlined,
            size: 20,
            color: SviriColors.peach,
          ),
          Expanded(
            child: SliderTheme(
              data: SliderTheme.of(context).copyWith(
                trackHeight: 5,
                activeTrackColor: SviriColors.peach,
                inactiveTrackColor: unplayed,
                thumbColor: SviriColors.peach,
              ),
              child: Slider(
                semanticFormatterCallback: (value) => 'Volume of $device ${value.round()}%',
                max: 100,
                value: volume.clamp(0, 100),
                onChanged: _drag,
                onChangeEnd: (volume) {
                  _dragged = null;
                  widget.player.setVolume(volume);
                },
              ),
            ),
          ),
        ],
      );
    },
  );
}
