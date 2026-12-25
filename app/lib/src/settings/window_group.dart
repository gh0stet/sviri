import 'package:material_ui/material_ui.dart';

import '../desktop/tray.dart';
import 'settings_page.dart';

/// What the app does without its window.
class WindowGroup extends StatelessWidget {
  const WindowGroup({super.key, required this.tray});

  final Tray tray;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: tray,
    builder: (context, _) => SettingsGroup(
      title: 'Start and close',
      children: [
        SwitchListTile(
          title: const Text('Keep running in the tray when closed'),
          subtitle: const Text(
            'Music goes on, and your phone can still connect. To end the app, right-click its '
            'icon next to the clock.',
          ),
          value: tray.keepInTray,
          onChanged: tray.setKeepInTray,
        ),
        SwitchListTile(
          title: const Text('Start with Windows'),
          subtitle: Text(
            tray.error ??
                (tray.keepInTray
                    ? 'Starts in the tray, without opening the window'
                    : 'Opens the window when you sign in'),
          ),
          value: tray.startsWithWindows,
          onChanged: tray.setStartWithWindows,
        ),
      ],
    ),
  );
}
