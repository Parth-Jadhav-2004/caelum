import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { useQueryClient } from "@tanstack/react-query";
import { ThemeProvider } from "@/lib/theme";
import { MotionConfig } from "motion/react";
import {
  Home,
  Clock3,
  ChartNoAxesColumn,
  Settings as SettingsIcon,
  BookOpen,
  Wand2,
} from "lucide-react";
import { CorrectionSettings } from "@/lib/correction-settings";
import { useEngine } from "@/hooks/use-engine";
import { useApp, type Page } from "@/stores/app";
import { ipc, errorText, IpcError, type Config, type ConfigPatch } from "@/lib/ipc";
import { action, Confirm } from "@/components/common";
import {
  SidebarProvider,
  Sidebar,
  SidebarHeader,
  SidebarContent,
  SidebarFooter,
  SidebarMenu,
  SidebarMenuItem,
  SidebarMenuButton,
  SidebarInset,
  SidebarTrigger,
  useSidebar,
} from "@/components/ui/sidebar";
import {
  CommandDialog,
  CommandInput,
  CommandList,
  CommandEmpty,
  CommandGroup,
  CommandItem,
} from "@/components/ui/command";
import { version } from "../package.json";
import { History } from "@/features/history";
import { CaelumBrand } from "@/components/brand";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { toast } from "sonner";
import { Dashboard, Statistics } from "@/features/dashboard";
const Styles = lazy(() =>
  import("@/features/styles").then((m) => ({ default: m.Styles })),
);
const Settings = lazy(() =>
  import("@/features/settings").then((m) => ({ default: m.Settings })),
);
const Dictionary = lazy(() =>
  import("@/features/settings").then((m) => ({ default: m.Dictionary })),
);
const Setup = lazy(() =>
  import("@/features/setup").then((m) => ({ default: m.Setup })),
);
const pages = [
  { id: "home", title: "Home", icon: Home },
  { id: "history", title: "History", icon: Clock3 },
  { id: "dictionary", title: "Dictionary", icon: BookOpen },
  { id: "styles", title: "Styles", icon: Wand2 },
  { id: "statistics", title: "Insights", icon: ChartNoAxesColumn },
  { id: "settings", title: "Settings", icon: SettingsIcon },
] as const;
function mergePatch(left: ConfigPatch, right: ConfigPatch): ConfigPatch {
  const result = { ...left };
  for (const section of Object.keys(right) as (keyof Config)[]) {
    Object.assign(result, {
      [section]: { ...left[section], ...right[section] },
    });
  }
  return result;
}
function changedFields(previous: Config | null, next: Config): ConfigPatch {
  if (!previous) return next;
  const patch: ConfigPatch = {};
  for (const section of Object.keys(next) as (keyof Config)[]) {
    const fields = Object.fromEntries(
      Object.entries(next[section]).filter(
        ([key, value]) =>
          JSON.stringify(value) !==
          JSON.stringify(
            (previous[section] as unknown as Record<string, unknown>)[key],
          ),
      ),
    );
    if (Object.keys(fields).length) Object.assign(patch, { [section]: fields });
  }
  return patch;
}
function FrontendReady() {
  useEffect(() => {
    // Mount inside Suspense so the smoke probe cannot pass on a loading shell.
    const timer = window.setTimeout(() => {
      void invoke("frontend_ready").catch(() => {});
    }, 100);
    return () => window.clearTimeout(timer);
  }, []);
  return null;
}
function InvalidSettings({ message, retry }: { message: string; retry: () => void }) {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const [backup, setBackup] = useState("");
  async function reset() {
    setBusy(true);
    setFailure("");
    try {
      const result = await ipc("settings.reset_invalid", {});
      setBackup(result.backup_path);
    } catch (error) {
      setFailure(errorText(error));
    } finally {
      setBusy(false);
    }
  }
  return (
    <main className="mx-auto max-w-lg space-y-5 p-8">
      <h1 className="text-xl font-medium">{backup ? "Settings reset" : "Caelum couldn’t read your settings."}</h1>
      {backup ? (
        <>
          <p role="status" className="break-all">Your original settings are backed up at {backup}.</p>
          <Button onClick={() => window.location.reload()}>Continue to setup</Button>
        </>
      ) : (
        <>
          <p className="break-all">{message}</p>
          <p>Edit the file and retry, or back it up and start setup again with default settings.</p>
          {failure && <p role="alert">{failure}</p>}
          <Button disabled={busy} onClick={retry}>Retry connection</Button>{" "}
          <Button disabled={busy} variant="outline" onClick={() => void reset()}>
            Back up and reset settings
          </Button>
        </>
      )}
    </main>
  );
}
function MobileSidebarOpener() {
  const { isMobile } = useSidebar();
  return isMobile ? (
    <header className="flex h-12 shrink-0 items-center px-4 sm:px-8">
      <SidebarTrigger />
    </header>
  ) : null;
}
export default function App() {
  const notice = useApp((s) => s.updateNotice);
  const openSettings = useApp((s) => s.openSettings);
  const page = useApp((s) => s.page),
    navigate = useApp((s) => s.navigate),
    engineError = useApp((s) => s.engineError);
  const [restarting, setRestarting] = useState(false),
    [command, setCommand] = useState(false),
    [config, setConfig] = useState<Config | null>(null),
    [saveState, setSaveState] = useState("Saved automatically");
  const updateVersion = notice?.channel === config?.desktop.update_channel ? notice?.version : null;
  const queued = !!notice?.queued;
  useEffect(() => {
    if (!updateVersion) return;
    const id = toast.info(queued ? "Update ready to install" : "New update available", {
      id: "caelum-update",
      description: queued
        ? `Reopen the installer to finish updating to Caelum ${updateVersion}.`
        : `Caelum ${updateVersion} is available.`,
      duration: Infinity,
      action: { label: "Review update", onClick: () => openSettings("System") },
    });
    return () => { toast.dismiss(id); };
  }, [updateVersion, queued, openSettings]);
  const draft = useRef<Config | null>(null);
  const pendingPatch = useRef<ConfigPatch>({});
  const failedPatch = useRef<ConfigPatch>({});
  const client = useQueryClient();
  const initialized = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const chain = useRef(Promise.resolve());
  const quitRequested = useRef(false);
  const commit = useCallback(
    async (next: Config) => {
      if (timer.current) clearTimeout(timer.current);
      timer.current = null;
      const patch = mergePatch(
        pendingPatch.current,
        changedFields(draft.current, next),
      );
      pendingPatch.current = {};
      draft.current = next;
      setConfig(next);
      setSaveState("Saving…");
      const operation = chain.current
        .catch(() => {})
        .then(async () => {
          // A preceding queued save may have failed after this edit was submitted.
          const config = mergePatch(failedPatch.current, patch);
          const result = await ipc("settings.save", { config }).catch((error) => {
            failedPatch.current = config;
            throw error;
          });
          failedPatch.current = {};
          setSaveState(result.warning ?? "Saved automatically");
          if (result.warning) toast.warning(result.warning);
          await client.invalidateQueries({ queryKey: ["bootstrap"] });
        });
      chain.current = operation;
      try {
        await operation;
      } catch (error) {
        setSaveState(`Not saved: ${errorText(error)}`);
        throw error;
      }
    },
    [client],
  );
  const flushSettings = useCallback(async () => {
    if (timer.current && draft.current) await commit(draft.current).catch(() => {});
    await chain.current.catch(() => {});
  }, [commit]);
  const onQuit = useCallback(() => {
    if (quitRequested.current) return;
    quitRequested.current = true;
    void action(async () => {
      try {
        await flushSettings();
        await invoke("quit_app", { discard: true });
      } finally {
        quitRequested.current = false;
      }
    });
  }, [flushSettings]);
  const bootstrap = useEngine(onQuit);
  const content = useRef<HTMLDivElement>(null);
  const configured = config !== null;
  useLayoutEffect(() => {
    if (!configured) return;
    content.current?.scrollTo?.({ top: 0, behavior: "instant" });
    // Setup focuses its own step heading once its lazy module has loaded.
    if (page !== "setup")
      content.current
        ?.querySelector<HTMLElement>("h1")
        ?.focus({ preventScroll: true });
  }, [page, configured]);
  useEffect(() => {
    if (!bootstrap.data || initialized.current) return;
    initialized.current = true;
    draft.current = bootstrap.data.config;
    setConfig(bootstrap.data.config);
    const { setup, config } = bootstrap.data;
    if (!setup.complete) navigate("setup");
    else void action(() => ipc("service.start", {}));

    const channel = config.desktop.update_channel;
    async function checkForUpdate() {
      let queuedVersion: string | undefined;
      // A queued Windows installer can be retried even with online checks off.
      if (/Windows/i.test(navigator.userAgent)) {
        const pending = await ipc("updates.pending", {}).catch(() => null);
        if (draft.current?.desktop.update_channel !== channel) return;
        if (pending?.state === "installed")
          toast.success(`Update confirmed: Caelum ${pending.version} is running.`);
        if (pending?.state === "queued") {
          queuedVersion = pending.version;
          useApp.setState({ updateNotice: { channel, version: pending.version, queued: true } });
        }
      }
      if (!setup.complete || !config.desktop.check_updates) return;
      const found = await ipc("updates.check", {});
      const desktop = draft.current?.desktop;
      if (found && !found.installed && found.version !== queuedVersion &&
          desktop?.check_updates && desktop.update_channel === channel)
        useApp.setState({ updateNotice: { channel, version: found.version } });
    }
    void checkForUpdate().catch(() => {});
  }, [bootstrap.data, navigate]);
  useEffect(() => {
    const saved = bootstrap.data?.config.stt;
    if (!initialized.current || !saved || !draft.current) return;
    const stt = { ...draft.current.stt };
    for (const key of ["engine", "local_model", "fallback"] as const) {
      if (!Object.hasOwn(pendingPatch.current.stt ?? {}, key) &&
          !Object.hasOwn(failedPatch.current.stt ?? {}, key))
        stt[key] = saved[key];
    }
    if (JSON.stringify(stt) !== JSON.stringify(draft.current.stt)) {
      draft.current = { ...draft.current, stt };
      setConfig(draft.current);
    }
  }, [bootstrap.data]);
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if (
        (e.ctrlKey || e.metaKey) &&
        e.key.toLowerCase() === "k" &&
        !e.repeat &&
        !e.defaultPrevented
      ) {
        e.preventDefault();
        setCommand((v) => !v);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);
  function change(next: Config) {
    if (next.desktop.update_channel !== draft.current?.desktop.update_channel) useApp.setState({ updateNotice: null });
    pendingPatch.current = mergePatch(
      pendingPatch.current,
      changedFields(draft.current, next),
    );
    draft.current = next;
    setConfig(next);
    setSaveState("Saving…");
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = null;
      void action(() => commit(draft.current ?? next));
    }, 200);
  }
  if (bootstrap.isError && bootstrap.error instanceof IpcError && bootstrap.error.code === "invalid_config")
    return <InvalidSettings message={bootstrap.error.message} retry={() => void bootstrap.refetch()} />;
  if (bootstrap.isError)
    return (
      <main className="mx-auto max-w-lg space-y-5 p-8">
        <h1 className="text-xl font-medium">Caelum couldn’t start.</h1>
        <details>
          <summary>Details</summary>
          <p>{errorText(bootstrap.error)}</p>
        </details>
        <Button
          onClick={() => {
            void bootstrap.refetch();
          }}
        >
          Retry connection
        </Button>
        <Button
          variant="outline"
          onClick={() => {
            void action(() => invoke("restart_app"));
          }}
        >
          Restart Caelum
        </Button>
      </main>
    );
  if (!config)
    return (
      <main aria-label="Loading Caelum" aria-busy="true" className="flex h-svh">
        <div
          className="hidden w-60 shrink-0 space-y-6 overflow-hidden border-r bg-sidebar px-4 py-6 md:block [[data-sidebar-collapsed=true]_&]:w-12 [[data-sidebar-collapsed=true]_&]:px-2 [[data-setup-complete=false]_&]:hidden"
          aria-hidden="true"
        >
          <Skeleton className="h-10 w-32" />
          {Array.from({ length: 5 }, (_, i) => (
            <Skeleton key={i} className="h-9" />
          ))}
        </div>
        <div className="min-w-0 flex-1 pt-12 md:pt-0">
          <div className="mx-auto max-w-5xl space-y-8 p-8">
            <Skeleton className="h-10 w-64 max-w-full" />
            <Skeleton className="h-40" />
            <Skeleton className="h-64" />
          </div>
        </div>
      </main>
    );
  return (
    <ThemeProvider
      theme={config.desktop.theme}
      colorTheme={config.desktop.color_theme}
      reducedMotion={config.app.reduced_motion}
      highContrast={config.app.high_contrast}
      sidebarVisible={config.desktop.sidebar_visible}
      setupComplete={bootstrap.data?.setup.complete ?? false}
    >
      <MotionConfig
        reducedMotion={config.app.reduced_motion ? "always" : "user"}
      >
        <TooltipProvider>
          <SidebarProvider
            open={config.desktop.sidebar_visible}
            onOpenChange={(v) =>
              change({
                ...config,
                desktop: { ...config.desktop, sidebar_visible: v },
              })
            }
          >
            <a
              href="#main-content"
              className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-background focus:p-3 focus:text-foreground"
            >
              Skip to content
            </a>
            {page !== "setup" && (
              <Sidebar
                id="main-navigation"
                collapsible="icon"
                role="navigation"
                aria-label="Main navigation"
              >
                <SidebarHeader className="h-24 flex-row items-center px-2">
                  <SidebarMenuButton
                    size="lg"
                    aria-label="Caelum home"
                    onClick={() => navigate("home")}
                    className="min-w-0 group-data-[collapsible=icon]:hidden"
                  >
                    <CaelumBrand />
                  </SidebarMenuButton>
                  <SidebarTrigger className="ml-auto shrink-0" />
                </SidebarHeader>
                <SidebarContent className="px-2">
                  {[pages.slice(0, 4), pages.slice(4)].map((group, i) => (
                    <SidebarMenu key={i} className={i ? "mt-6" : ""}>
                      {group.map(({ id, title, icon: Icon }) => (
                        <SidebarMenuItem key={id}>
                          <SidebarMenuButton
                            isActive={page === id}
                            aria-current={page === id ? "page" : undefined}
                            tooltip={title}
                            onClick={() => navigate(id)}
                            className="h-9"
                          >
                            <Icon />
                            <span className="group-data-[collapsible=icon]:sr-only">
                              {title}
                            </span>
                            {page === id && (
                              <span className="ml-auto size-1.5 rounded-full bg-accent-brand group-data-[collapsible=icon]:hidden" />
                            )}
                          </SidebarMenuButton>
                        </SidebarMenuItem>
                      ))}
                    </SidebarMenu>
                  ))}
                </SidebarContent>
                <SidebarFooter className="gap-4 p-4 group-data-[collapsible=icon]:p-2">
                  <div className="flex items-center justify-between text-meta group-data-[collapsible=icon]:hidden">
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => void action(() => invoke("open_docs"))}
                    >
                      Help
                    </Button>
                    <span className="flex items-center gap-2 text-muted-foreground">
                      {updateVersion && (
                        <span
                          className="size-1.5 rounded-full bg-foreground"
                          role="img"
                          aria-label="Update available"
                        />
                      )}
                      {version}
                    </span>
                  </div>
                </SidebarFooter>
              </Sidebar>
            )}
            <SidebarInset>
              {page !== "setup" && <MobileSidebarOpener />}
              <div
                ref={content}
                id="main-content"
                tabIndex={-1}
                aria-label={
                  page === "setup"
                    ? "Setup"
                    : pages.find((p) => p.id === page)?.title
                }
                className={`min-h-0 min-w-0 flex-1 overflow-auto overscroll-contain ${page === "setup" ? "" : "[scrollbar-gutter:stable]"}`}
              >
                {engineError && (
                  <div
                    role="alert"
                    className="mx-8 mt-8 flex flex-wrap items-center justify-between gap-4 rounded-lg border border-destructive/30 bg-destructive/10 p-4 text-sm"
                  >
                    <div className="min-w-0 space-y-1">
                      <p className="font-medium">Caelum stopped.</p>
                      <p className="break-words text-meta">{engineError}</p>
                    </div>
                    <Button
                      variant="outline"
                      onClick={() => setRestarting(true)}
                    >
                      Restart Caelum
                    </Button>
                  </div>
                )}
                <Suspense fallback={<Skeleton className="m-8 h-80" />}>
                  <div
                    key={page}
                    className={
                      page === "setup"
                        ? "screen-enter h-full"
                        : "screen-enter mx-auto max-w-5xl px-4 py-8 sm:px-8"
                    }
                  >
                    {(page === "home" || page === "history") && (
                      <CorrectionSettings.Provider value={{ config, commit }}>
                        {page === "home" ? <Dashboard config={config} /> : <History />}
                      </CorrectionSettings.Provider>
                    )}
                    {page === "statistics" && <Statistics />}
                    {page === "styles" && <Styles config={config} change={change} saveState={saveState} />}
                    {page === "dictionary" && (
                      <div className="space-y-8">
                        <h1 tabIndex={-1} className="text-title font-semibold">
                          Dictionary
                        </h1>
                        <Dictionary config={config} change={change} />
                      </div>
                    )}
                    {page === "settings" && (
                      <Settings
                        config={config}
                        change={change}
                        saveState={saveState}
                        commit={commit}
                      />
                    )}{" "}
                    {page === "setup" && (
                      <Setup config={config} commit={commit} />
                    )}
                  </div>
                  <FrontendReady />
                </Suspense>
              </div>
            </SidebarInset>
          </SidebarProvider>
          <CommandDialog open={command} onOpenChange={setCommand}>
            <CommandInput placeholder="Go to…" />
            <CommandList>
              <CommandEmpty>No matching page.</CommandEmpty>
              <CommandGroup heading="Navigation">
                {[
                  ...pages,
                  ...(bootstrap.data?.setup.complete && page !== "setup"
                    ? [
                        {
                          id: "setup",
                          title: "Manage keys",
                          icon: SettingsIcon,
                        },
                      ]
                    : []),
                ].map(({ id, title, icon: Icon }) => (
                  <CommandItem
                    key={id}
                    onSelect={() => {
                      navigate(id as Page);
                      setCommand(false);
                    }}
                  >
                    <Icon />
                    {title}
                  </CommandItem>
                ))}
              </CommandGroup>
            </CommandList>
          </CommandDialog>
          <Confirm
            open={restarting}
            title="Restart Caelum?"
            detail="An active or retryable recording may be discarded, and unsaved settings may be lost. Recording and transcription requests will not be replayed."
            confirm="Restart Caelum"
            onCancel={() => setRestarting(false)}
            onConfirm={async () => {
              await flushSettings();
              await invoke("restart_app", { discard: true });
            }}
          />
          <Toaster closeButton />
        </TooltipProvider>
      </MotionConfig>
    </ThemeProvider>
  );
}
