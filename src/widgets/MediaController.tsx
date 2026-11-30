// Windows SMTC "Now Playing": album art, two-line metadata, prev / play-pause / next.
// Liner (tryliner.fun) is prioritized by the backend; when it is the source the card shows a
// subtle "Liner" pill and the artwork focuses the player window (or launches it).
// With artwork the cover fills the whole tile edge to edge (iOS Now Playing): a 350 ms crossfade +
// zoom between tracks, a multi-stop scrim and text shadows keep the controls readable on any cover.
// A seek bar runs along the bottom edge (2x1 / 3x1, players that report a timeline), and the wheel
// over the tile sets the playing app's own volume (its session in the per-app mixer).

import { Music, Pause, Play, SkipBack, SkipForward } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { WidgetCard } from "../components/ui";
import { useI18n } from "../i18n";
import { clamp, formatClock } from "../lib/format";
import { errorMessage, ipc } from "../lib/ipc";
import { useMedia, useNow, usePreview } from "../lib/hooks";
import type { AppAudio, MediaState, WidgetProps } from "../types/winglass";
import { wheelStep } from "./VolumeWidget";

function sourceName(aumid: string): string {
  const base = aumid.split("!").pop() ?? aumid;
  const name = base.replace(/\.exe$/i, "").split(/[._]/).filter(Boolean).pop() ?? "";
  return name ? name.charAt(0).toUpperCase() + name.slice(1) : "";
}

/** "Spotify.exe" / "chrome" / "MSEdge" -> "spotify" / "chrome" / "msedge". */
function exeKey(name: string): string {
  const base = (name.split("!").pop() ?? name).split(/[\\/]/).pop() ?? "";
  return base.toLowerCase().replace(/\.exe$/, "");
}

/** The mixer entry of the app behind the SMTC session (packaged players may not match). */
function sourceSession(apps: AppAudio[], sourceApp: string): AppAudio | undefined {
  const key = exeKey(sourceApp);
  return key ? apps.find((a) => !a.isSystem && exeKey(a.exe) === key) : undefined;
}

/** Position now: the player's last report advanced by the time spent playing since. */
function livePosition(media: MediaState, now: number): number {
  const elapsed = media.status === "Playing" && media.positionAt > 0 ? Math.max(0, now - media.positionAt) : 0;
  return Math.min(media.durationMs, media.positionMs + elapsed);
}

function SeekBar({ media, onError }: { media: MediaState; onError: (message: string) => void }) {
  const { t } = useI18n();
  const preview = usePreview();
  const playing = media.status === "Playing";
  const now = useNow(playing ? 500 : 30_000);
  // A click shows its target at once, until the player reports the new position.
  const [held, setHeld] = useState<{ ms: number; at: number; reportedAt: number } | null>(null);
  const holding = held && held.reportedAt === media.positionAt && now - held.at < 2500;
  const position = holding ? Math.min(media.durationMs, held.ms + (playing ? now - held.at : 0)) : livePosition(media, now);
  const seek = (ms: number) => {
    const target = clamp(ms, 0, media.durationMs);
    setHeld({ ms: target, at: Date.now(), reportedAt: media.positionAt });
    if (!preview) ipc.mediaSeek(target).catch((e) => onError(errorMessage(e)));
  };
  const label = `${formatClock(position / 1000)} / ${formatClock(media.durationMs / 1000)}`;
  return (
    <div
      role="slider"
      tabIndex={0}
      aria-label={t("media.seek")}
      aria-valuemin={0}
      aria-valuemax={Math.round(media.durationMs / 1000)}
      aria-valuenow={Math.round(position / 1000)}
      aria-valuetext={label}
      title={label}
      data-no-drag
      className="lb-seek lb-focus"
      onClick={(e) => {
        e.stopPropagation();
        const r = e.currentTarget.getBoundingClientRect();
        seek(((e.clientX - r.left) / r.width) * media.durationMs);
      }}
      onKeyDown={(e) => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        e.stopPropagation();
        seek(position + (e.key === "ArrowRight" ? 5000 : -5000));
      }}
    >
      <div className="lb-seek-track">
        <div className="lb-seek-fill" style={{ width: `${media.durationMs > 0 ? (position / media.durationMs) * 100 : 0}%` }} />
      </div>
    </div>
  );
}

/** Wheel over the tile -> the playing app's volume, with a short-lived "Spotify 45 %" badge. */
function useSourceVolume(media: MediaState, onError: (message: string) => void) {
  const preview = usePreview();
  const lastWheel = useRef(0);
  const sessions = useRef<{ list: AppAudio[]; at: number }>({ list: [], at: 0 });
  const [badge, setBadge] = useState<{ name: string; volume: number } | null>(null);
  const hideTimer = useRef<number | null>(null);
  useEffect(() => () => void (hideTimer.current && window.clearTimeout(hideTimer.current)), []);

  const onWheel = async (e: React.WheelEvent) => {
    if (preview || !media.available) return;
    // The dock scrolls horizontally on the wheel: this tile keeps it.
    e.stopPropagation();
    const now = performance.now();
    const step = wheelStep(e.deltaY, now - lastWheel.current);
    lastWheel.current = now;
    if (!step) return;
    if (Date.now() - sessions.current.at > 2000) {
      sessions.current = { list: await ipc.getAudioSessions().catch(() => []), at: Date.now() };
    }
    const app = sourceSession(sessions.current.list, media.sourceApp);
    if (!app) return;
    app.volume = clamp(app.volume + step, 0, 100);
    setBadge({ name: app.name || exeKey(app.exe), volume: app.volume });
    if (hideTimer.current) window.clearTimeout(hideTimer.current);
    hideTimer.current = window.setTimeout(() => setBadge(null), 1200);
    ipc.setAppVolume(app.pid, app.volume).catch((err) => onError(errorMessage(err)));
  };
  return { onWheel, badge };
}

function VolumeBadge({ badge }: { badge: { name: string; volume: number } | null }) {
  if (!badge) return null;
  return (
    <div aria-live="polite" className="lb-media-volume pointer-events-none">
      <span className="truncate">{badge.name}</span>
      <span className="tabular-nums">{badge.volume}%</span>
    </div>
  );
}

function LinerPill() {
  return (
    <span
      data-testid="liner-pill"
      className="shrink-0 rounded-full px-1.5 font-semibold uppercase tracking-wide"
      style={{
        fontSize: "calc(var(--lb-small) - 2px)",
        lineHeight: "1.55",
        color: "var(--lb-text)",
        background: "color-mix(in srgb, var(--lb-accent) 30%, transparent)",
        boxShadow: "inset 0 0 0 1px color-mix(in srgb, var(--lb-accent) 55%, transparent)",
      }}
    >
      Liner
    </span>
  );
}

/** Full-bleed artwork: each new cover crossfades in over the previous one, which is then dropped. */
function CoverArt({ src }: { src: string }) {
  const [layers, setLayers] = useState([{ src, key: 0 }]);
  useEffect(() => {
    setLayers((l) => {
      const top = l[l.length - 1];
      return top.src === src ? l : [top, { src, key: top.key + 1 }];
    });
  }, [src]);
  return layers.map((layer, i) => (
    <img
      key={layer.key}
      src={layer.src}
      alt=""
      draggable={false}
      className="lb-cover"
      onAnimationEnd={i > 0 ? () => setLayers([layer]) : undefined}
    />
  ));
}

export function MediaController({ span }: WidgetProps) {
  const media = useMedia();
  const preview = usePreview();
  const { t } = useI18n();
  const [error, setError] = useState<string | null>(null);
  const { onWheel, badge } = useSourceVolume(media, setError);
  const playing = media.status === "Playing";
  const idle = !media.available || !media.title;
  // Artwork is a one-click path to Liner: focus it when it is the source, launch it when idle.
  const artOpensLiner = !preview && (media.isLiner || idle);

  const run = (action: "toggle" | "next" | "previous") => {
    if (preview) return;
    setError(null);
    ipc.mediaCommand(action).catch((e) => setError(errorMessage(e)));
  };

  const openLiner = () => {
    setError(null);
    // "Liner is not installed" is expected for people who use another player: stay quiet.
    ipc.mediaOpenSource().catch((e) => media.isLiner && setError(errorMessage(e)));
  };

  const artInner = media.thumbnail ? (
    <img src={media.thumbnail} alt="" className="h-full w-full object-cover" draggable={false} />
  ) : (
    <Music size={16} className="lb-muted" />
  );
  const artClass = "flex aspect-square h-[calc(100%-8px)] shrink-0 items-center justify-center overflow-hidden rounded-[9px] border-none p-0";
  const art = artOpensLiner ? (
    <button
      data-no-drag
      className={`${artClass} lb-focus`}
      style={{ background: "var(--lb-card-hover)" }}
      title={media.isLiner ? t("media.showLiner") : t("media.openLiner")}
      aria-label={media.isLiner ? t("media.showLiner") : t("media.openLiner")}
      onClick={(e) => {
        e.stopPropagation();
        openLiner();
      }}
    >
      {artInner}
    </button>
  ) : (
    <div className={artClass} style={{ background: "var(--lb-card-hover)" }}>
      {artInner}
    </div>
  );

  if (idle) {
    return (
      <WidgetCard span={span} padded={false} className="pl-1 pr-2">
        <div className="flex h-full w-full items-center gap-2">
          {art}
          <div className="min-w-0 flex-1 leading-tight">
            <div className="truncate font-semibold">{t("media.notPlaying")}</div>
            {span !== "1x1" && (
              <div className="truncate lb-muted" style={{ fontSize: "var(--lb-small)" }}>
                {t("media.hint")}
              </div>
            )}
          </div>
        </div>
      </WidgetCard>
    );
  }

  const playButton = (
    <button
      className="lb-icon-btn pointer-events-auto shrink-0"
      style={{ width: 28, height: 28, background: "var(--lb-accent)", color: "#fff" }}
      onClick={(e) => {
        e.stopPropagation();
        run("toggle");
      }}
      aria-label={playing ? t("common.pause") : t("common.play")}
    >
      {playing ? <Pause size={13} fill="currentColor" /> : <Play size={13} fill="currentColor" className="translate-x-[1px]" />}
    </button>
  );

  const secondLine = media.artist || sourceName(media.sourceApp);
  const state = playing ? t("media.playing") : t("media.paused");
  const transport = (
    <>
      {span === "3x1" && (
        <button
          className="lb-icon-btn pointer-events-auto h-6 w-6 shrink-0"
          disabled={!media.canPrevious}
          onClick={(e) => {
            e.stopPropagation();
            run("previous");
          }}
          aria-label={t("common.previous")}
        >
          <SkipBack size={13} fill="currentColor" />
        </button>
      )}
      {playButton}
      {span !== "1x1" && (
        <button
          className="lb-icon-btn pointer-events-auto h-6 w-6 shrink-0"
          disabled={!media.canNext}
          onClick={(e) => {
            e.stopPropagation();
            run("next");
          }}
          aria-label={t("common.next")}
        >
          <SkipForward size={13} fill="currentColor" />
        </button>
      )}
    </>
  );
  const meta = (
    <div className="min-w-0 flex-1 leading-tight">
      <div className="truncate font-semibold">{media.title}</div>
      <div className="flex min-w-0 items-center gap-1" style={{ fontSize: "var(--lb-small)" }}>
        <span className="truncate lb-muted">{secondLine}</span>
        {media.isLiner && span !== "1x1" && <LinerPill />}
      </div>
    </div>
  );

  const seekBar = span !== "1x1" && media.canSeek && media.durationMs > 0 && <SeekBar media={media} onError={setError} />;
  const title = error ?? `${media.title} — ${secondLine} · ${state}\n${t("media.wheelHint")}`;

  if (media.thumbnail) {
    return (
      <WidgetCard span={span} title={title} onWheel={onWheel} padded={false} className="lb-media-cover pl-3 pr-2">
        <CoverArt src={media.thumbnail} />
        <div aria-hidden className="lb-cover-scrim" />
        {artOpensLiner && (
          <button
            className="lb-cover-hit lb-focus"
            title={media.isLiner ? t("media.showLiner") : t("media.openLiner")}
            aria-label={media.isLiner ? t("media.showLiner") : t("media.openLiner")}
            onClick={(e) => {
              e.stopPropagation();
              openLiner();
            }}
          />
        )}
        {/* Clicks fall through to the artwork button except on the transport controls. */}
        <div className="pointer-events-none relative flex h-full w-full min-w-0 items-center gap-2">
          {meta}
          {transport}
        </div>
        {seekBar}
        <VolumeBadge badge={badge} />
      </WidgetCard>
    );
  }

  return (
    <WidgetCard span={span} title={title} onWheel={onWheel} padded={false} className="pl-1 pr-2">
      <div className="flex h-full w-full items-center gap-2">
        {art}
        {meta}
        {transport}
      </div>
      {seekBar}
      <VolumeBadge badge={badge} />
    </WidgetCard>
  );
}
