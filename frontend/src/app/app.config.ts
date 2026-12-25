import {
  ErrorHandler,
  ApplicationConfig,
  LOCALE_ID,
  isDevMode,
  provideBrowserGlobalErrorListeners,
  provideZonelessChangeDetection,
} from '@angular/core';
import { provideHttpClient, withFetch, withInterceptors } from '@angular/common/http';
import { provideRouter, withComponentInputBinding, withInMemoryScrolling } from '@angular/router';

import { registerLocaleData } from '@angular/common';
import localeEnGb from '@angular/common/locales/en-GB';

import { provideServiceWorker } from '@angular/service-worker';

import { routes } from './app.routes';
import { authInterceptor } from './auth';
import { TelemetryErrorHandler, failedRequestInterceptor } from './error-reporting';

// Angular defaults LOCALE_ID to `en-US` whatever the browser is set to, so
// `| date` would render US dates to a UK reader — a different knob from
// `toLocaleString()`, which follows the browser, so the two can disagree in one
// render. The locale data must be registered too, or the pipe throws on month
// and day names.
registerLocaleData(localeEnGb);

export const appConfig: ApplicationConfig = {
  providers: [
    { provide: ErrorHandler, useClass: TelemetryErrorHandler },
    provideBrowserGlobalErrorListeners(),
    { provide: LOCALE_ID, useValue: 'en-GB' },
    provideZonelessChangeDetection(),
    provideHttpClient(withFetch(), withInterceptors([authInterceptor, failedRequestInterceptor])),
    // Route params bind to component inputs (:id → TaskView.id), so the URL is
    // the source of truth for which task is open. Back returns to where a screen
    // was left; the router can do that only while the page scrolls, not a box in it.
    provideRouter(
      routes,
      withComponentInputBinding(),
      withInMemoryScrolling({ scrollPositionRestoration: 'enabled' }),
    ),
    provideServiceWorker('ngsw-worker.js', {
      enabled: !isDevMode(),
      registrationStrategy: 'registerWhenStable:30000',
    }),
  ],
};
