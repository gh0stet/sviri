import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'android_player.dart';
import 'motion.dart';
import 'phone/only_there.dart';
import 'phone/phone_theme.dart';
import 'phone_player.dart';
import 'platform.dart';
import 'rust/api/sync.dart';
import 'theme.dart';

/// Lets the user choose where the music plays: the computer, this phone, or what is connected to it.
Future<void> showOutputSheet(BuildContext context, PhonePlayer player) {
  unawaited(player.here.refreshOutputs());
  return showModalBottomSheet<void>(
    context: context,
    sheetAnimationStyle: Motion.sheet,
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
}

/// Where songs play that the user taps. The picked device has its volume with it.
class OutputChoice extends StatelessWidget {
  const OutputChoice({super.key, required this.player, this.onPicked});

  final PhonePlayer player;
  final VoidCallback? onPicked;

  Future<void> _pickHere(BuildContext context) async {
    final navigator = Navigator.of(context, rootNavigator: true);
    final problem = await player.pickHere();
    onPicked?.call();
    if (problem != null && navigator.mounted) {
      await showOnlyThere(navigator.context, player, problem);
    }
  }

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
          if (player.paired)
            _Device(
              icon: Icons.laptop_rounded,
              title: title,
              text: switch (player.computerLink) {
                ComputerLink.connected when there != null && there.playing =>
                  'Playing ${there.song!.title}',
                ComputerLink.connected => 'This phone is the remote control',
                ComputerLink.searching || ComputerLink.off =>
                  'Out of reach. Until it is there, songs on this phone play here.',
                ComputerLink.tooOld => 'Update Sviri on that computer first',
              },
              picked: onComputer,
              playing: there?.playing ?? false,
              onPick: () {
                player.pickComputer();
                onPicked?.call();
              },
              children: [if (there != null) VolumeSlider(player: player, onBurgundy: onComputer)],
            ),
          _Device(
            icon: Icons.smartphone_rounded,
            title: 'This phone',
            text: !player.paired
                ? null
                : !onComputer
                ? 'Plays the songs that are on this phone'
                : there != null && there.playing
                ? 'The music goes on here, if the song is on this phone'
                : 'Only songs that are on this phone',
            picked: !onComputer,
            playing: !onComputer && player.here.playing,
            onPick: () => _pickHere(context),
            children: [
              const SizedBox(height: 10),
              for (final output in player.here.outputs)
                _Output(
                  icon: output.kind == PhoneOutputKind.speaker
                      ? Icons.volume_down_rounded
                      : outputIcon(output),
                  title: output.title,
                  used: output.used,
                  inPicked: !onComputer,
                  onTap: () async {
                    await player.here.useOutput(output);
                    if (onComputer && context.mounted) await _pickHere(context);
                  },
                ),
              _Output(
                icon: Icons.bluetooth_searching_rounded,
                title: 'Connect a Bluetooth speaker',
                used: false,
                inPicked: !onComputer,
                onTap: Platform.openBluetooth,
              ),
              VolumeSlider(player: player, here: true, onBurgundy: !onComputer),
            ],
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
    required this.children,
  });

  final IconData icon;
  final String title;
  final String? text;
  final bool picked;
  final bool playing;
  final VoidCallback onPick;

  /// Its volume, and what it can be heard from.
  final List<Widget> children;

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
                          if (text case final text?)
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
                ...children,
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// A speaker or headphones inside the card of this phone.
class _Output extends StatelessWidget {
  const _Output({
    required this.icon,
    required this.title,
    required this.used,
    required this.inPicked,
    required this.onTap,
  });

  final IconData icon;
  final String title;
  final bool used;

  /// The card around it is the picked one, and so it is burgundy.
  final bool inPicked;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final accent = inPicked ? SviriColors.peach : context.colors.primary;
    return Semantics(
      button: true,
      selected: used,
      child: InkWell(
        borderRadius: BorderRadius.circular(12),
        onTap: onTap,
        child: SizedBox(
          height: 48,
          child: Row(
            children: [
              SizedBox(width: 28, child: Icon(icon, size: 22, color: accent)),
              const SizedBox(width: 18),
              Expanded(
                child: Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: 16,
                    fontWeight: used ? FontWeight.w700 : FontWeight.w500,
                    color: inPicked ? onBurgundy : null,
                  ),
                ),
              ),
              if (used) Icon(Icons.check, size: 22, color: accent),
            ],
          ),
        ),
      ),
    );
  }
}

IconData outputIcon(PhoneOutput? output) => switch (output?.kind) {
  null || PhoneOutputKind.speaker => Icons.smartphone_rounded,
  PhoneOutputKind.bluetooth => Icons.bluetooth_audio_rounded,
  PhoneOutputKind.wired => Icons.headphones_rounded,
  PhoneOutputKind.usb => Icons.usb_rounded,
  PhoneOutputKind.hdmi => Icons.tv_rounded,
};

/// Says where the music plays, which opens the choice, and has the volume there.
class OutputBar extends StatelessWidget {
  const OutputBar({super.key, required this.player});

  final PhonePlayer player;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      final there = player.computer != null;
      final output = player.here.output;
      final name = there
          ? player.computerName
          : output == null || output.kind == PhoneOutputKind.speaker
          ? 'This phone'
          : output.title;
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
                          there ? Icons.laptop_rounded : outputIcon(output),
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

/// The volume of the device that plays, or with [here] always that of this phone.
class VolumeSlider extends StatefulWidget {
  const VolumeSlider({super.key, required this.player, this.here = false, this.onBurgundy = true});

  final PhonePlayer player;
  final bool here;
  final bool onBurgundy;

  @override
  State<VolumeSlider> createState() => _VolumeSliderState();
}

class _VolumeSliderState extends State<VolumeSlider> {
  /// The Wi-Fi does not need to hear about every pixel.
  static const _sendEvery = Duration(milliseconds: 80);

  double? _dragged;
  bool get _ofPhone => widget.here || widget.player.computer == null;
  void _send(double volume) =>
      _ofPhone ? widget.player.here.setVolume(volume) : widget.player.setVolume(volume);
  final _sinceSent = Stopwatch()..start();

  void _drag(double volume) {
    setState(() => _dragged = volume);
    if (_sinceSent.elapsed < _sendEvery) return;
    _sinceSent.reset();
    _send(volume);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.player,
    builder: (context, _) {
      final volume = _dragged ?? (_ofPhone ? widget.player.here.volume : widget.player.volume);
      final device = _ofPhone ? 'this phone' : 'the computer';
      final color = widget.onBurgundy ? SviriColors.peach : context.colors.primary;
      return Row(
        children: [
          Icon(
            volume == 0 ? Icons.volume_off_outlined : Icons.volume_up_outlined,
            size: 20,
            color: color,
          ),
          Expanded(
            child: SliderTheme(
              data: SliderTheme.of(context).copyWith(
                trackHeight: 5,
                activeTrackColor: color,
                inactiveTrackColor: widget.onBurgundy ? unplayed : context.colors.outlineVariant,
                thumbColor: color,
              ),
              child: Slider(
                semanticFormatterCallback: (value) => 'Volume of $device ${value.round()}%',
                max: 100,
                value: volume.clamp(0, 100),
                onChanged: _drag,
                onChangeEnd: (volume) {
                  _dragged = null;
                  _send(volume);
                },
              ),
            ),
          ),
        ],
      );
    },
  );
}
