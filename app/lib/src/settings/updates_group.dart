import 'package:material_ui/material_ui.dart';

import '../desktop/update_dialog.dart';
import '../desktop/updater.dart';
import 'settings_page.dart';

class UpdatesGroup extends StatelessWidget {
  const UpdatesGroup({super.key, required this.updater});

  final Updater updater;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: updater,
    builder: (context, _) => SettingsGroup(
      title: 'Updates',
      children: [
        SwitchListTile(
          title: const Text('Check once a day'),
          subtitle: const Text(
            'Asks GitHub for the newest version. GitHub sees your IP address, as with any '
            'download. Nothing about you or your music is sent.',
          ),
          value: updater.automatic,
          onChanged: updater.setAutomatic,
        ),
        ListTile(
          title: Text(switch (updater.release) {
            null => 'Check for updates',
            final release => 'Version ${release.version} is available',
          }),
          onTap: () {
            UpdateDialog.show(context, updater);
            if (updater.release == null) updater.check();
          },
        ),
      ],
    ),
  );
}
