import 'dart:io';

import '../rust/api/firewall.dart' as rust;

/// What the system does with phones that want to connect.
class Firewall {
  const Firewall();

  Future<rust.FirewallAccess> access() => rust.firewallAccess();

  /// Returns false if the user did not give permission.
  Future<bool> allowPhones() => rust.allowPhones();

  Future<void> openNetworkSettings() => Process.start('explorer.exe', ['ms-settings:network']);
}
