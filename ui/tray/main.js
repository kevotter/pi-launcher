import { createApp } from 'vue';
import PrimeVue from 'primevue/config';
import base from '@primeuix/themes/aura/base';
import button from '@primeuix/themes/aura/button';
import divider from '@primeuix/themes/aura/divider';
import toggleswitch from '@primeuix/themes/aura/toggleswitch';
import TrayApp from './TrayApp.vue';
import './tray.css';

// The popover renders Button, Divider and ToggleSwitch and nothing else.
// `@primeuix/themes/aura` re-exports every component's tokens inside one object
// literal, so importing it defeats tree-shaking: the tray would ship token sets
// for ~90 components it never mounts. Taking the base tokens plus only the
// three component modules keeps the same look at a fraction of the bundle.
const trayTheme = {
  ...base,
  components: { button, divider, toggleswitch },
};

createApp(TrayApp)
  .use(PrimeVue, {
    ripple: false,
    theme: { preset: trayTheme, options: { darkModeSelector: 'system' } },
  })
  .mount('#app');
