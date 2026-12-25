import {
  Component,
  ElementRef,
  computed,
  effect,
  inject,
  linkedSignal,
  viewChild,
} from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatChipsModule } from '@angular/material/chips';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';
import { map } from 'rxjs';

import {
  BUCKETS,
  Bucket,
  EVERYTHING,
  MINE,
  STATUS_ICON,
  STATUS_LABEL,
  WHO_LABEL,
  Who,
  holderLabel,
  inBucket,
  parseWho,
  whoParam,
} from './holder';
import { Rank } from './rank';
import { matches } from './search';
import { TaskStore } from './task-store';

/** Rows drawn at a time: thousands at once would hold up every keystroke of a search. */
const PAGE = 50;

const DAY = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short' });
const DAY_UTC = new Intl.DateTimeFormat('en-GB', {
  day: 'numeric',
  month: 'short',
  timeZone: 'UTC',
});

/**
 * The open list in the backend's order (rank, then id), so lines don't move
 * while read; or the closed list, newest first. Whose, open or closed, and the
 * search all live in the URL, so a link or a back keeps them; all filter on
 * screen with no round trip.
 */
@Component({
  selector: 'app-list-view',
  templateUrl: './list-view.html',
  styleUrl: './list-view.scss',
  imports: [
    RouterLink,
    MatButtonModule,
    MatButtonToggleModule,
    MatChipsModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    Rank,
  ],
})
export class ListView {
  private store = inject(TaskStore);
  private route = inject(ActivatedRoute);
  private router = inject(Router);

  readonly statusIcon = STATUS_ICON;
  readonly statusLabel = STATUS_LABEL;
  readonly whoLabel = WHO_LABEL;
  readonly buckets = BUCKETS;

  private params = toSignal(this.route.queryParamMap);

  /** `?done=1`, the menu's "Finished work": the closed list instead of the open. */
  readonly closedView = computed(() => this.params()?.has('done') ?? false);
  readonly query = computed(() => this.params()?.get('q') ?? '');

  readonly loading = computed(() =>
    this.closedView() ? this.store.closed() === null && !this.failed() : this.store.loading(),
  );
  readonly failed = computed(() =>
    this.closedView() ? this.store.closedFailed() : this.store.failed(),
  );

  /** Whether there is a list to draw: once one has arrived, a failed reload leaves it. */
  readonly arrived = computed(() =>
    this.closedView() ? this.store.closed() !== null : this.store.arrived(),
  );

  /** What the URL says to show. Anything unrecognised is the default. */
  readonly who = toSignal(
    this.route.queryParamMap.pipe(map((params) => parseWho(params.get('who')))),
    { initialValue: MINE },
  );

  /** The bucket the toggle row shows as selected, or none while one holder is in focus. */
  readonly bucket = computed(() => {
    const who = this.who();
    return who.kind === 'bucket' ? who.bucket : null;
  });

  /** The one holder shown, by name: arriving from `/who`, a name is what was tapped. */
  readonly focused = computed(() => {
    const who = this.who();
    if (who.kind === 'bucket') return null;
    const known = [...this.store.tasks(), ...(this.store.closed() ?? [])];
    const match = known.find((task) => inBucket(task.assignee, who, null));
    // A holder with no task here still draws its chip, or "Nothing here" says nothing.
    return match ? holderLabel(match.assignee) : who.id;
  });

  readonly shown = computed(() => {
    const source = this.closedView() ? (this.store.closed() ?? []) : this.store.tasks();
    return source.filter(
      (task) =>
        // While `/api/me` loads, `inBucket` treats null as any person, so the list isn't
        // briefly empty.
        inBucket(task.assignee, this.who(), this.store.personId()) && matches(task, this.query()),
    );
  });

  /** How many of them are drawn: a page, and another each time its end comes near. */
  private readonly drawn = linkedSignal({
    source: () => [this.closedView(), this.who(), this.query()],
    computation: () => PAGE,
  });
  /** The line under the last row drawn, while there are more. */
  private readonly end = viewChild<ElementRef<HTMLElement>>('end');

  /**
   * A row draws a holder or a filer, never both: the filer fills the space a pile
   * task leaves, exactly where a person scanning the pile has to decide.
   */
  readonly rows = computed(() =>
    this.shown()
      .slice(0, this.drawn())
      .map((task) => ({
        task,
        holder: holderLabel(task.assignee),
        filer: task.assignee.kind === 'nobody' ? (task.filed_by ?? null) : null,
        // A deadline is a day, so it is read in UTC or it shifts by one west of it.
        due: task.due ? DAY_UTC.format(new Date(task.due)) : null,
        closed: task.closed_at ? DAY.format(new Date(task.closed_at)) : null,
      })),
  );

  readonly doing = computed(() => this.shown().filter((t) => t.status === 'doing').length);

  constructor() {
    this.store.ensure();
    effect(() => {
      if (this.closedView()) this.store.ensureClosed();
    });
    // Back from a task further down, the rows as far as it are drawn at once, or
    // the router has nothing to scroll back to.
    const left = this.router.currentNavigation()?.previousNavigation?.finalUrl?.toString() ?? '';
    const id = Number(/^\/t\/(\d+)$/.exec(left)?.[1]);
    const row = this.shown().findIndex((task) => task.id === id);
    if (row >= PAGE) this.drawn.set(row + PAGE);
    effect((onCleanup) => {
      // Watched afresh for each page, so an end still in reach is seen again.
      this.drawn();
      const end = this.end()?.nativeElement;
      if (!end) return;
      const watch = new IntersectionObserver(
        (seen) => {
          if (seen.some((one) => one.isIntersecting)) this.drawn.update((count) => count + PAGE);
        },
        // The next page is drawn before the end of this one is on screen.
        { rootMargin: '0px 0px 800px' },
      );
      watch.observe(end);
      onCleanup(() => watch.disconnect());
    });
  }

  retry(): void {
    this.store.refresh();
  }

  pickClosed(closed: boolean): void {
    this.setParams({ done: closed ? '1' : null });
  }

  search(text: string): void {
    this.setParams({ q: text === '' ? null : text });
  }

  /**
   * Navigate, so the selection survives a reload and can be linked; `replaceUrl`
   * keeps back meaning the previous screen, not the previous keystroke. Merged,
   * so picking one filter keeps the others.
   */
  private setParams(queryParams: Record<string, string | null>): void {
    void this.router.navigate([], {
      relativeTo: this.route,
      queryParams,
      queryParamsHandling: 'merge',
      replaceUrl: true,
    });
  }

  pickWho(who: Who): void {
    this.setParams({ who: whoParam(who) });
  }

  /** The toggles set a bucket; the focused chip clears to everything. */
  pickBucket(bucket: Bucket): void {
    this.pickWho({ kind: 'bucket', bucket });
  }

  clearFocus(): void {
    this.pickWho(EVERYTHING);
  }
}
