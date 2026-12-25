import { Component, computed, inject } from '@angular/core';
import { MatIconModule } from '@angular/material/icon';
import { MatListModule } from '@angular/material/list';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { RouterLink } from '@angular/router';
import { scaffoldTitle } from '@xinutec/ui-scaffold';

import { focusOn, holderLabel, whoParam } from './holder';
import { Holder } from './models';
import { TaskStore } from './task-store';

/**
 * Who has what, as `open / total`: the total is why this screen exists (`0` and
 * `0 / 56` are idle and cleared). The backend's order, so it matches
 * `task sessions`.
 */
@Component({
  selector: 'app-who-view',
  templateUrl: './who-view.html',
  styleUrl: './who-view.scss',
  imports: [RouterLink, MatIconModule, MatListModule, MatProgressBarModule],
})
export class WhoView {
  private store = inject(TaskStore);
  readonly extrasFailed = this.store.extrasFailed;
  readonly loading = this.store.loading;

  readonly icon: Record<Holder['kind'], string> = {
    session: 'smart_toy',
    person: 'person',
    nobody: 'inbox',
  };

  readonly rows = computed(() =>
    this.store.holders().map((holder) => ({
      ...holder,
      label: holderLabel(holder),
      focus: whoParam(focusOn(holder)),
    })),
  );

  constructor() {
    scaffoldTitle(() => 'Who has what');
    this.store.ensure();
  }
}
