import { createApp } from 'vue';
import PrimeVue from 'primevue/config';
import TrayApp from './TrayApp.vue';
import { trayTheme } from './theme.js';
import './tray.css';

createApp(TrayApp)
  .use(PrimeVue, {
    ripple: false,
    theme: { preset: trayTheme, options: { darkModeSelector: 'system' } },
  })
  .mount('#app');
