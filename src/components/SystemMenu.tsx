// The Windows button at the far left of the dock, right against the app icons, and its menu laid out
// like the Windows 11 Start menu in glass: app search on top, the WinGlass pins as an « Épinglé » grid,
// option rows with liquid glass switches (network, Bluetooth, Mode Clear, Ambiance Musique, Do not
// disturb) and Windows settings, and the user + power footer (lock, sleep, restart and shut down, the last two behind an
// in-menu confirmation). Closes on an outside click or Escape.

import {
  ArrowLeft,
  Bluetooth,
  ChevronRight,
  LayoutGrid,
  EthernetPort,
  Lock,
  Moon,
  MoonStar,
  Music2,
  PanelsTopLeft,
  Power,
  RotateCcw,
  Search,
  Settings,
  SlidersHorizontal,
  User,
  Wifi,
  WifiOff,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { AppIcon } from "./AppIcon";
import { LiquidGlassToggle } from "./LiquidGlassToggle";
import { PanelBackdrop, type BackdropState } from "./PanelBackdrop";
import { Popover, openSettings } from "./ui";
import { useI18n } from "../i18n";
import { patchSettings, useSettings } from "../lib/hooks";
import { errorMessage, ipc } from "../lib/ipc";
import { useRadios } from "../widgets/SystemWidgets";
import { THEMES } from "../engine/ThemeEngine";
import type { AppHit } from "../types/winglass";

/** Icons share one stroke weight across the button and the menu. */
const STROKE = 1.75;
/** Start-menu surface: radius 24, padding 14 -> inner tiles and rows use 24 - 14 = 10. */
const RADIUS = 24;
const PAD = 14;
const INNER = RADIUS - PAD;
/** Width of the Start-style menu (the native-options list keeps the same card). */
const MENU_WIDTH = 540;
/** Pinned grid: 6 columns x 2 rows, like the Windows 11 Start menu. */
const PINNED_MAX = 12;

const SURFACE: CSSProperties = {
  borderRadius: RADIUS,
  padding: PAD,
  background: "var(--lb-menu)",
  border: "1px solid rgb(255 255 255 / 0.14)",
  boxShadow: "inset 0 1px 0 rgb(255 255 255 / 0.16), inset 0 0 0 1px rgb(255 255 255 / 0.03), var(--lb-shadow)",
  backdropFilter: "blur(30px) saturate(170%)",
  WebkitBackdropFilter: "blur(30px) saturate(170%)",
};

type PowerKind = "lock" | "sleep" | "restart" | "shutdown";

/** Superellipse (n = 5) tile: Apple-style continuous-curvature corners instead of circular ones. */
function squircle(x: number, y: number, s: number, n = 5, steps = 48): string {
  const a = s / 2;
  const pts: string[] = [];
  for (let i = 0; i < steps; i++) {
    const t = (i / steps) * 2 * Math.PI;
    const c = Math.cos(t);
    const si = Math.sin(t);
    pts.push(`${(x + a + a * Math.sign(c) * Math.abs(c) ** (2 / n)).toFixed(2)},${(y + a + a * Math.sign(si) * Math.abs(si) ** (2 / n)).toFixed(2)}`);
  }
  return `M${pts.join("L")}Z`;
}

const TILE = 8.3;
const TILES = [
  [1, 1],
  [10.7, 1],
  [1, 10.7],
  [10.7, 10.7],
].map(([x, y]) => squircle(x, y, TILE));

/** WinGlass "Spatial Glass Tiles" mark (same design as the app icon, public/favicon.svg): four
 *  translucent frosted panes with a luminance gradient, a specular rim and a faint cyan edge glint.
 *  Follows the text color, so it turns graphite on the light theme. */
export function WindowsGlyph({ size }: { size: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 20 20" aria-hidden style={{ overflow: "visible" }}>
      <defs>
        <linearGradient id="lb-win-pane" x1="0" y1="0" x2="0.3" y2="1">
          <stop offset="0%" style={{ stopColor: "var(--lb-text)", stopOpacity: 0.62 }} />
          <stop offset="55%" style={{ stopColor: "var(--lb-text)", stopOpacity: 0.34 }} />
          <stop offset="100%" style={{ stopColor: "var(--lb-text)", stopOpacity: 0.22 }} />
        </linearGradient>
        <radialGradient id="lb-win-gloss" cx="0.28" cy="0" r="0.85">
          <stop offset="0%" stopColor="#fff" stopOpacity="0.45" />
          <stop offset="55%" stopColor="#fff" stopOpacity="0" />
        </radialGradient>
        <linearGradient id="lb-win-rim" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" style={{ stopColor: "var(--lb-text)", stopOpacity: 1 }} />
          <stop offset="100%" style={{ stopColor: "var(--lb-text)", stopOpacity: 0.4 }} />
        </linearGradient>
      </defs>
      {TILES.map((d) => (
        <g key={d}>
          <path d={d} fill="url(#lb-win-pane)" />
          <path d={d} fill="url(#lb-win-gloss)" />
          <path d={d} transform="translate(-0.22 -0.22)" fill="none" stroke="#7ff1ff" strokeOpacity="0.45" strokeWidth="0.45" />
          <path d={d} fill="none" stroke="url(#lb-win-rim)" strokeWidth="0.7" />
        </g>
      ))}
    </svg>
  );
}

/** One app in the « Épinglé » grid / search results: icon over a two-line-max name, like Start. */
function AppCell({ name, iconKey, onClick, active, testId }: { name: string; iconKey: string; onClick: () => void; active?: boolean; testId: string }) {
  return (
    <button
      data-testid={testId}
      data-active={active || undefined}
      title={name}
      className="lb-row lb-focus flex min-w-0 flex-col items-center gap-1.5 border-none bg-transparent px-1 pb-1.5 pt-2.5"
      style={{ borderRadius: INNER, color: "var(--lb-text)" }}
      onClick={onClick}
    >
      <AppIcon iconKey={iconKey} size={30} />
      <span className="line-clamp-2 w-full text-center text-[11px] leading-tight">{name}</span>
    </button>
  );
}

/** One option at the bottom of the Start menu: icon, name and the liquid glass switch (or a chevron for
 *  links such as Ethernet / Windows settings). The whole row toggles; the switch mirrors it. */
function OptionRow(props: { icon: LucideIcon; label: string; title: string; checked?: boolean | null; busy?: boolean; onClick: () => void; testId: string }) {
  const { icon: Icon, label, title, checked, busy, onClick, testId } = props;
  const isSwitch = checked !== undefined;
  return (
    <div
      data-testid={testId}
      title={title}
      className="lb-row flex min-w-0 items-center gap-2.5 py-1.5 pl-2.5 pr-2"
      style={{ borderRadius: INNER, background: "rgb(255 255 255 / 0.05)", boxShadow: "inset 0 0 0 1px rgb(255 255 255 / 0.07)", opacity: busy ? 0.6 : 1 }}
    >
      <Icon size={16} strokeWidth={STROKE} className="shrink-0" style={{ color: checked ? "var(--lb-accent)" : "var(--lb-muted)" }} />
      <span className="min-w-0 flex-1 truncate text-[12px] font-medium">{label}</span>
      {isSwitch ? (
        <LiquidGlassToggle size={20} label={label} onText="" offText="" checked={checked === true} disabled={busy || checked === null} onChange={onClick} />
      ) : (
        <button className="lb-icon-btn lb-focus h-7 w-7 shrink-0" style={{ borderRadius: INNER - 3 }} aria-label={title} onClick={onClick}>
          <ChevronRight size={15} strokeWidth={STROKE} />
        </button>
      )}
    </div>
  );
}

/** Footer icon button (WinGlass settings, native options, power). */
function FooterButton({ icon: Icon, label, onClick, testId, expanded }: { icon: LucideIcon; label: string; onClick: () => void; testId: string; expanded?: boolean }) {
  return (
    <button data-testid={testId} title={label} aria-label={label} aria-expanded={expanded} className="lb-icon-btn lb-focus h-9 w-9" style={{ borderRadius: INNER }} onClick={onClick}>
      <Icon size={17} strokeWidth={STROKE} />
    </button>
  );
}

// shortcut: labels are the requested French strings, not i18n keys; move them to translations.ts if the menu must follow the UI language.
const WINX: (readonly [string, string] | null)[] = [
  ["apps", "Applications installées"],
  ["power-options", "Options d'alimentation"],
  ["eventvwr", "Observateur d'événements"],
  ["system", "Système"],
  ["devmgmt", "Gestionnaire de périphériques"],
  ["network", "Connexions réseau"],
  ["diskmgmt", "Gestion des disques"],
  ["compmgmt", "Gestion de l'ordinateur"],
  ["terminal", "Terminal"],
  ["terminal-admin", "Terminal (administrateur)"],
  null,
  ["taskmgr", "Gestionnaire des tâches"],
  ["settings", "Paramètres"],
  ["explorer", "Explorateur de fichiers"],
  ["search", "Rechercher"],
  ["run", "Exécuter"],
  null,
];

function WinxRow({ label, onClick, testId, chevron, expanded }: { label: string; onClick: () => void; testId: string; chevron?: boolean; expanded?: boolean }) {
  return (
    <button
      data-testid={testId}
      aria-expanded={expanded}
      className="lb-row lb-focus flex w-full items-center gap-2.5 border-none bg-transparent px-2 py-[5px] text-left"
      style={{ borderRadius: INNER }}
      onClick={onClick}
    >
      <span className="min-w-0 flex-1 truncate text-[12px] font-medium">{label}</span>
      {chevron && <ChevronRight size={14} strokeWidth={STROKE} className="shrink-0 lb-faint" style={{ transform: expanded ? "rotate(90deg)" : undefined, transition: "transform 160ms ease" }} />}
    </button>
  );
}

const Separator = () => <div className="mx-1.5 my-1 h-px" style={{ background: "var(--lb-track)" }} />;

function SystemMenuBody({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const settings = useSettings();
  const { state, toggle, busy, last } = useRadios();
  const [confirm, setConfirm] = useState<"restart" | "shutdown" | null>(null);
  const [view, setView] = useState<"main" | "winx">("main");
  const [powerOpen, setPowerOpen] = useState(false);
  const [powerMenu, setPowerMenu] = useState(false);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<AppHit[]>([]);
  const [pinned, setPinned] = useState<{ name: string; path: string; iconKey: string }[]>([]);
  const [userName, setUserName] = useState("");
  const firstRef = useRef<HTMLDivElement | null>(null);
  const searchRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    // Start opens with the caret in the search box; the native-options list focuses its first row.
    if (view === "main") searchRef.current?.focus({ preventScroll: true });
    else firstRef.current?.querySelector<HTMLButtonElement>("button")?.focus({ preventScroll: true });
  }, [view]);

  useEffect(() => {
    // Pins in their saved order (the dock lists them first), at most two rows.
    void ipc
      .listApps()
      .then((apps) => setPinned(apps.flatMap((a) => (a.pinnedPath ? [{ name: a.name, path: a.pinnedPath, iconKey: a.iconKey }] : [])).slice(0, PINNED_MAX)))
      .catch(() => undefined);
    void ipc.userDisplayName().then(setUserName).catch(() => undefined);
  }, []);

  useEffect(() => {
    const q = query.trim();
    if (!q) return;
    let alive = true;
    // Short debounce: the index answers fast, this only spares a call per keystroke.
    const timer = window.setTimeout(() => {
      void ipc
        .searchInstalledApps(q)
        .then((r) => alive && setResults(r))
        .catch(() => alive && setResults([]));
    }, 90);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [query]);

  const winx = (id: string, label: string) => {
    onClose();
    ipc.openWinxItem(id).catch((err) => {
      void ipc.pushToast({ id: `winx-${id}`, kind: "system", title: t("sysmenu.failed", { action: label }), subtitle: errorMessage(err) });
    });
  };

  const settingsPage = (uri: string) => {
    onClose();
    void ipc.openTarget(uri).catch(() => undefined);
  };

  const power = (kind: PowerKind) => {
    onClose();
    ipc.powerAction(kind).catch((err) => {
      void ipc.pushToast({ id: `power-${kind}`, kind: "system", title: t("sysmenu.failed", { action: t(`sysmenu.${kind}`) }), subtitle: errorMessage(err) });
    });
  };

  const networkType = last?.networkType ?? "disconnected";
  const wifi = state("wifi");
  const wifiStatus = wifi === null ? t("sysmenu.unavailable") : networkType === "wifi" ? (last?.networkAdapter ? `${t("sysmenu.connected")} · ${last.networkAdapter}` : t("sysmenu.connected")) : wifi ? t("sysmenu.on") : t("sysmenu.off");
  const ethernet = networkType === "ethernet";
  const bluetooth = state("bluetooth");

  const powerItems: { kind: PowerKind; icon: LucideIcon }[] = [
    { kind: "lock", icon: Lock },
    { kind: "sleep", icon: MoonStar },
    { kind: "restart", icon: RotateCcw },
    { kind: "shutdown", icon: Power },
  ];

  if (view === "winx") {
    return (
      <div role="dialog" aria-label={t("sysmenu.winx")} data-testid="winx-menu" ref={firstRef}>
        <button
          data-testid="winx-back"
          className="lb-row lb-focus flex w-full items-center gap-2 border-none bg-transparent px-2 py-1.5 text-left"
          style={{ borderRadius: INNER }}
          onClick={() => setView("main")}
        >
          <ArrowLeft size={15} strokeWidth={STROKE} className="shrink-0 lb-muted" />
          <span className="text-[12px] font-semibold">{t("sysmenu.winx")}</span>
        </button>
        <Separator />
        {WINX.map((item, i) => (item ? <WinxRow key={item[0]} testId={`winx-${item[0]}`} label={item[1]} onClick={() => winx(item[0], item[1])} /> : <Separator key={`sep-${i}`} />))}
        <WinxRow testId="winx-power" label="Arrêter ou se déconnecter" chevron expanded={powerOpen} onClick={() => setPowerOpen((o) => !o)} />
        {powerOpen && (
          <div className="pl-3" role="group" aria-label="Arrêter ou se déconnecter">
            {confirm ? (
              <div data-testid="sysmenu-confirm" className="px-1.5 pb-1 pt-1.5" role="alertdialog" aria-label={t(`sysmenu.${confirm}`)}>
                <div className="pb-2.5 text-[12px] leading-snug">{confirm === "restart" ? t("sysmenu.confirmRestart") : t("sysmenu.confirmShutdown")}</div>
                <div className="flex items-center justify-end gap-3">
                  <button className="lb-focus border-none bg-transparent px-1 py-1 text-[12px] lb-muted" onClick={() => setConfirm(null)} autoFocus>
                    {t("sysmenu.cancel")}
                  </button>
                  <button
                    data-testid="sysmenu-confirm-ok"
                    className="lb-focus border-none px-3 py-1.5 text-[12px] font-semibold"
                    style={{ borderRadius: INNER - 2, background: "var(--lb-red)", color: "#fff" }}
                    onClick={() => power(confirm)}
                  >
                    {t(`sysmenu.${confirm}`)}
                  </button>
                </div>
              </div>
            ) : (
              <>
                <WinxRow testId="winx-signout" label="Se déconnecter" onClick={() => winx("signout", "Se déconnecter")} />
                <WinxRow testId="winx-sleep" label="Veille" onClick={() => power("sleep")} />
                <WinxRow testId="winx-shutdown" label="Arrêter" onClick={() => setConfirm("shutdown")} />
                <WinxRow testId="winx-restart" label="Redémarrer" onClick={() => setConfirm("restart")} />
              </>
            )}
          </div>
        )}
        <WinxRow testId="winx-desktop" label="Bureau" onClick={() => winx("desktop", "Bureau")} />
      </div>
    );
  }

  const launch = (path: string) => {
    onClose();
    ipc.launchApp(path).catch((err) => void ipc.pushToast({ id: `launch-${path}`, kind: "system", title: t("sysmenu.failed", { action: path }), subtitle: errorMessage(err) }));
  };
  const hits = query.trim() ? results : null;

  return (
    <div role="dialog" aria-label={t("sysmenu.title")} data-testid="system-menu" className="relative">
      {/* Search, as on Start: typing switches the grid to matching apps; Enter opens the first. */}
      <label className="flex h-10 items-center gap-2.5 rounded-full px-4" style={{ background: "rgb(0 0 0 / 0.22)", boxShadow: "inset 0 1px 2px rgb(0 0 0 / 0.35), inset 0 0 0 1px rgb(255 255 255 / 0.1)" }}>
        <Search size={16} strokeWidth={2.2} className="shrink-0" style={{ color: "var(--lb-accent)" }} />
        <input
          ref={searchRef}
          data-testid="sysmenu-search"
          value={query}
          spellCheck={false}
          placeholder={t("sysmenu.searchPlaceholder")}
          aria-label={t("sysmenu.searchPlaceholder")}
          className="min-w-0 flex-1 border-none bg-transparent text-[13px] outline-none placeholder:text-[var(--lb-muted)]"
          style={{ color: "var(--lb-text)" }}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && hits?.[0]) launch(hits[0].path);
            if (e.key === "Escape" && query) {
              e.preventDefault();
              e.stopPropagation();
              setQuery("");
            }
          }}
        />
      </label>

      <div className="flex items-baseline px-2 pb-1 pt-4">
        <span className="flex-1 text-[13px] font-semibold">{hits ? t("sysmenu.results") : t("sysmenu.pinned")}</span>
      </div>
      <div className="grid min-h-[150px] grid-cols-6 content-start gap-1" role="list">
        {hits
          ? hits.slice(0, PINNED_MAX).map((hit, i) => <AppCell key={hit.path} testId="sysmenu-hit" name={hit.name} iconKey={hit.path} active={i === 0} onClick={() => launch(hit.path)} />)
          : pinned.map((app) => <AppCell key={app.path} testId="sysmenu-pin" name={app.name} iconKey={app.iconKey} onClick={() => launch(app.path)} />)}
        {(hits ? hits.length === 0 : pinned.length === 0) && (
          <div className="col-span-6 px-2 py-6 text-center text-[12px] lb-muted">{hits ? t("search.noResults") : t("sysmenu.noPins")}</div>
        )}
      </div>

      {/* Options, each with the liquid glass switch (two columns, so the menu still fits above the dock). */}
      <div className="mt-2 grid grid-cols-2 gap-1.5" role="group" aria-label={t("sysmenu.appearance")}>
        {ethernet ? (
          <OptionRow testId="sysmenu-ethernet" icon={EthernetPort} label={t("sysmenu.ethernet")} title={`${t("sysmenu.ethernet")} · ${t("sysmenu.connected")}`} onClick={() => settingsPage("ms-settings:network-ethernet")} />
        ) : (
          <OptionRow testId="sysmenu-wifi" icon={wifi === false ? WifiOff : Wifi} label={t("sysmenu.wifi")} title={`${t("sysmenu.wifi")} · ${wifiStatus}`} checked={wifi} busy={busy === "wifi"} onClick={() => void toggle("wifi")} />
        )}
        <OptionRow
          testId="sysmenu-bluetooth"
          icon={Bluetooth}
          label={t("sysmenu.bluetooth")}
          title={`${t("sysmenu.bluetooth")} · ${bluetooth === null ? t("sysmenu.unavailable") : bluetooth ? t("sysmenu.on") : t("sysmenu.off")}`}
          checked={bluetooth}
          busy={busy === "bluetooth"}
          onClick={() => void toggle("bluetooth")}
        />
        <OptionRow testId="sysmenu-clear" icon={PanelsTopLeft} label={t("sysmenu.clear")} title={t("sysmenu.clearHint")} checked={settings?.clearMode ?? false} onClick={() => void patchSettings((x) => ({ ...x, clearMode: !x.clearMode }))} />
        <OptionRow testId="sysmenu-ambiance" icon={Music2} label={t("sysmenu.ambiance")} title={t("sysmenu.ambianceHint")} checked={settings?.musicAmbiance ?? false} onClick={() => void patchSettings((x) => ({ ...x, musicAmbiance: !x.musicAmbiance }))} />
        <OptionRow testId="sysmenu-dnd" icon={Moon} label={t("sysmenu.dnd")} title={t("sysmenu.dndHint")} checked={settings?.doNotDisturb ?? false} onClick={() => void patchSettings((x) => ({ ...x, doNotDisturb: !x.doNotDisturb }))} />
        <OptionRow testId="sysmenu-windows-settings" icon={Settings} label={t("sysmenu.windowsSettings")} title={t("sysmenu.windowsSettings")} onClick={() => settingsPage("ms-settings:")} />
      </div>

      {/* Footer band, as on Start: the user on the left, settings and power on the right. */}
      <div className="-mx-[14px] -mb-[14px] mt-3 flex items-center gap-1 px-4 py-2.5" style={{ background: "rgb(0 0 0 / 0.2)", borderTop: "1px solid rgb(255 255 255 / 0.08)", borderRadius: `0 0 ${RADIUS}px ${RADIUS}px` }}>
        <button
          data-testid="sysmenu-account"
          className="lb-row lb-focus flex min-w-0 items-center gap-2.5 border-none bg-transparent py-1 pl-1 pr-3"
          style={{ borderRadius: 999, color: "var(--lb-text)" }}
          title={t("sysmenu.account")}
          onClick={() => settingsPage("ms-settings:yourinfo")}
        >
          <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full" style={{ background: "rgb(255 255 255 / 0.85)", color: "#3a3a40" }}>
            <User size={17} strokeWidth={2.2} />
          </span>
          <span className="truncate text-[12.5px] font-medium">{userName}</span>
        </button>
        <span className="flex-1" />
        <FooterButton testId="sysmenu-winglass-settings" icon={SlidersHorizontal} label={t("sysmenu.winglassSettings")} onClick={() => { onClose(); openSettings("general"); }} />
        <FooterButton testId="sysmenu-winx" icon={LayoutGrid} label={t("sysmenu.winx")} onClick={() => setView("winx")} />
        <FooterButton testId="sysmenu-power" icon={Power} label={t("sysmenu.power")} expanded={powerMenu} onClick={() => { setPowerMenu((o) => !o); setConfirm(null); }} />
      </div>

      {/* Power flyout above the power button, as on Start. */}
      {powerMenu && (
        <div data-testid="sysmenu-power-menu" role="menu" aria-label={t("sysmenu.power")} className="absolute bottom-[46px] right-0 z-10 w-[220px] p-1.5" style={{ ...SURFACE, padding: 6, borderRadius: 14 }}>
          {confirm ? (
            <div data-testid="sysmenu-confirm" className="px-1.5 pb-1 pt-1.5" role="alertdialog" aria-label={t(`sysmenu.${confirm}`)}>
              <div className="pb-2.5 text-[12px] leading-snug">{confirm === "restart" ? t("sysmenu.confirmRestart") : t("sysmenu.confirmShutdown")}</div>
              <div className="flex items-center justify-end gap-3">
                <button data-testid="sysmenu-confirm-cancel" className="lb-focus border-none bg-transparent px-1 py-1 text-[12px] lb-muted" onClick={() => setConfirm(null)} autoFocus>
                  {t("sysmenu.cancel")}
                </button>
                <button
                  data-testid="sysmenu-confirm-ok"
                  className="lb-focus border-none px-3 py-1.5 text-[12px] font-semibold"
                  style={{ borderRadius: 8, background: "var(--lb-red)", color: "#fff" }}
                  onClick={() => power(confirm)}
                >
                  {t(`sysmenu.${confirm}`)}
                </button>
              </div>
            </div>
          ) : (
            powerItems.map(({ kind, icon: Icon }) => (
              <button
                key={kind}
                role="menuitem"
                data-testid={`sysmenu-${kind}`}
                className="lb-row lb-focus flex w-full items-center gap-2.5 border-none bg-transparent px-2.5 py-2 text-left"
                style={{ borderRadius: 8, color: kind === "shutdown" ? "var(--lb-red)" : "var(--lb-text)" }}
                onClick={() => (kind === "restart" || kind === "shutdown" ? setConfirm(kind) : power(kind))}
              >
                <Icon size={16} strokeWidth={STROKE} />
                <span className="text-[12.5px]">{kind === "sleep" ? t("sysmenu.sleepFull") : t(`sysmenu.${kind}`)}</span>
              </button>
            ))
          )}
        </div>
      )}
    </div>
  );
}

/**
 * Real glass under the Start menu (glass themes): the backend captures the desktop behind the card (the
 * panel region Settings uses; Settings keeps it while open) and this paints it blurred, saturated and
 * dimmed by its luminance, under a light sheen and the specular rim. Until a frame lands (or without
 * capture) the card keeps its frosted `--lb-menu` surface.
 */
function MenuGlass() {
  const ref = useRef<HTMLDivElement | null>(null);
  const [state, setState] = useState<BackdropState>("pending");
  useEffect(() => {
    const card = ref.current?.parentElement;
    if (!card) return;
    let timer = 0;
    const send = () => {
      window.clearTimeout(timer);
      // After the liquid opening (440 ms): the card is scaled while it plays.
      timer = window.setTimeout(() => {
        const r = card.getBoundingClientRect();
        void ipc.setMenuBackdrop([r.left, r.top, r.width, r.height]).catch(() => undefined);
      }, 480);
    };
    const observer = new ResizeObserver(send);
    observer.observe(card);
    send();
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
      void ipc.setMenuBackdrop(null).catch(() => undefined);
    };
  }, []);
  return (
    <div
      ref={ref}
      aria-hidden
      data-state={state}
      className="lb-menu-glass lb-glass-rim pointer-events-none overflow-hidden"
      // Inline: `.lb-glass-rim` sets `position: relative`, which would collapse the layer to 0 px.
      style={{ position: "absolute", inset: 0, borderRadius: RADIUS }}
    >
      <PanelBackdrop onState={setState} />
      <div className="lb-menu-glass-veil absolute inset-0" />
    </div>
  );
}

export function WindowsButton() {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLButtonElement | null>(null);
  const settings = useSettings();
  const glass = settings ? (THEMES[settings.theme]?.usesGlassShader ?? false) && !settings.clearMode : false;
  return (
    <>
      <button
        ref={ref}
        data-testid="windows-button"
        data-no-drag
        className="lb-winbtn lb-focus flex shrink-0 items-center justify-center"
        title={t("sysmenu.button")}
        aria-label={t("sysmenu.button")}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        <WindowsGlyph size={18} />
      </button>
      <Popover anchor={ref} open={open} onClose={() => setOpen(false)} width={MENU_WIDTH} surface={SURFACE} testId="system-menu-popover">
        {glass && <MenuGlass />}
        <div className="relative">
          <SystemMenuBody onClose={() => setOpen(false)} />
        </div>
      </Popover>
    </>
  );
}
