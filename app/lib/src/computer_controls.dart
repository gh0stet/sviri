import 'package:material_ui/material_ui.dart';

import 'phone_player.dart';
import 'rust/api/player.dart' show PlayerRepeat;
import 'rust/api/sync.dart';

/// Lets the user choose between the computer and this phone.
Future<void> showOutputSheet(BuildContext context, PhonePlayer player) =>
    showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (context) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            OutputChoice(player: player, onPicked: () => Navigator.pop(context)),
            ComputerVolume(player: player),
          ],
        ),
      ),
    );

/// Where songs play that the user taps.
class OutputChoice extends StatelessWidget {
  const OutputChoice({super.key, required this.player, this.onPicked});

  final PhonePlayer player;
  final VoidCallback? onPicked;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      Widget choice(IconData icon, String title, String text, bool picked, VoidCallback pick) =>
          ListTile(
            leading: Icon(icon),
            title: Text(title),
            subtitle: Text(text),
            selected: picked,
            trailing: picked ? const Icon(Icons.check, semanticLabel: 'Chosen') : null,
            onTap: () {
              if (!picked) pick();
              onPicked?.call();
            },
          );
      final onComputer = player.computerPicked;
      return Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          choice(
            Icons.computer,
            'Play on ${player.computerName}',
            switch (player.computerLink) {
              ComputerLink.connected => 'This phone is the remote control',
              ComputerLink.searching ||
              ComputerLink.off => 'Out of reach. Until it is there, songs on this phone play here.',
              ComputerLink.tooOld => 'Update Music on that computer first',
            },
            onComputer,
            player.pickComputer,
          ),
          choice(
            Icons.smartphone,
            'Play on this phone',
            'Only songs that are on this phone',
            !onComputer,
            player.pickHere,
          ),
        ],
      );
    },
  );
}

/// Says where the music plays, and opens the choice.
class OutputButton extends StatelessWidget {
  const OutputButton({super.key, required this.player});

  final PhonePlayer player;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) => player.paired
        ? TextButton.icon(
            onPressed: () => showOutputSheet(context, player),
            icon: Icon(player.computer == null ? Icons.smartphone : Icons.computer),
            label: Text(
              player.computer == null ? 'On this phone' : 'On ${player.computerName}',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          )
        : const SizedBox.shrink(),
  );
}

/// Shuffle and repeat of the computer's player, around [child].
class ComputerModes extends StatelessWidget {
  const ComputerModes({super.key, required this.player, required this.child});

  final PhonePlayer player;
  final Widget child;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    child: child,
    builder: (context, child) {
      final computer = player.computer;
      final active = Theme.of(context).colorScheme.primary;
      return Row(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          if (computer != null)
            IconButton(
              tooltip: computer.shuffle ? 'Shuffle is on' : 'Shuffle is off',
              color: computer.shuffle ? active : null,
              onPressed: player.toggleShuffle,
              icon: const Icon(Icons.shuffle),
            ),
          child!,
          if (computer != null)
            IconButton(
              tooltip: switch (computer.repeat) {
                PlayerRepeat.off => 'Repeat is off',
                PlayerRepeat.all => 'Repeats the whole list',
                PlayerRepeat.one => 'Repeats this song',
              },
              color: computer.repeat == PlayerRepeat.off ? null : active,
              onPressed: player.cycleRepeat,
              icon: Icon(computer.repeat == PlayerRepeat.one ? Icons.repeat_one : Icons.repeat),
            ),
        ],
      );
    },
  );
}

/// The volume of the computer, while this phone controls it.
class ComputerVolume extends StatefulWidget {
  const ComputerVolume({super.key, required this.player});

  final PhonePlayer player;

  @override
  State<ComputerVolume> createState() => _ComputerVolumeState();
}

class _ComputerVolumeState extends State<ComputerVolume> {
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
      final computer = widget.player.computer;
      if (computer == null) return const SizedBox.shrink();
      final volume = _dragged ?? (computer.muted ? 0 : computer.volume);
      return Padding(
        padding: const EdgeInsets.symmetric(horizontal: 16),
        child: Row(
          children: [
            Icon(volume == 0 ? Icons.volume_off : Icons.volume_up, size: 20),
            Expanded(
              child: Slider(
                semanticFormatterCallback: (value) => 'Volume of the computer ${value.round()}%',
                max: 100,
                value: volume.clamp(0, 100),
                onChanged: _drag,
                onChangeEnd: (volume) {
                  _dragged = null;
                  widget.player.setVolume(volume);
                },
              ),
            ),
          ],
        ),
      );
    },
  );
}
