import base from '@primeuix/themes/aura/base';
import button from '@primeuix/themes/aura/button';
import divider from '@primeuix/themes/aura/divider';
import toggleswitch from '@primeuix/themes/aura/toggleswitch';

// The popover renders Button, Divider and ToggleSwitch and nothing else.
// `@primeuix/themes/aura` re-exports every component's token set inside one
// object literal, so importing it defeats tree-shaking: the tray would ship
// tokens for ~90 components it never mounts. The base tokens plus only these
// three component modules keep the identical look at a fraction of the bundle.
//
// `main.js` and `TrayApp.test.js` both import this module on purpose: when the
// test used to mount the full preset, a component whose tokens went missing
// here still passed while the real tray rendered unstyled.
export const trayTheme = {
  ...base,
  components: { button, divider, toggleswitch },
};
