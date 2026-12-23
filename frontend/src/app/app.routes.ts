import { Routes } from '@angular/router';

import { ListView } from './list-view';
import { NewView } from './new-view';
import { TaskView } from './task-view';
import { WhoView } from './who-view';

/**
 * Routes for the SPA — a real table (fleet convention):
 *
 *   /         → the open list, or the closed one with ?done=1; searched by ?q=
 *               and filtered by holder: ?who=mine|sessions|pile, or
 *               ?who=session:<id> / ?who=person:<id> for exactly one
 *   /t/:id    → one task: its prose, its status, who holds it, its history
 *   /new      → file one
 *   /who      → who holds what: open/total per session, per person, and the pile
 */
export const routes: Routes = [
  { path: '', component: ListView },
  { path: 't/:id', component: TaskView, data: { up: { path: '/', label: 'all tasks' } } },
  { path: 'new', component: NewView, data: { up: { path: '/', label: 'all tasks' } } },
  { path: 'who', component: WhoView, data: { up: { path: '/', label: 'all tasks' } } },
  { path: '**', redirectTo: '' },
];
