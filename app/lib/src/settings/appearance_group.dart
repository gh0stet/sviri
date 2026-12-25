import 'package:material_ui/material_ui.dart';

import '../settings.dart';
import 'settings_page.dart';

const themeSetting = Setting('theme', ThemeMode.dark, ThemeMode.values);

class AppearanceGroup extends StatelessWidget {
  const AppearanceGroup({super.key, required this.settings});

  final Settings settings;

  @override
  Widget build(BuildContext context) => SettingsGroup(
    title: 'Appearance',
    children: [
      ListenableBuilder(
        listenable: settings,
        builder: (context, _) => ChoiceTile(
          title: 'Theme',
          value: settings.get(themeSetting),
          choices: const {
            ThemeMode.dark: 'Black',
            ThemeMode.light: 'Light',
            ThemeMode.system: 'Same as the system',
          },
          onChanged: (theme) => settings.set(themeSetting, theme),
        ),
      ),
    ],
  );
}
