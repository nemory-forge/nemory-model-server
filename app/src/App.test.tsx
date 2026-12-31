import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import type { AppUpdateProgress, RuntimeProgress } from "./UpdateSettings";

const backend = vi.hoisted(() => ({ invoke: vi.fn(), openUrl: vi.fn(), data: {} as Record<string, unknown>, updateListeners: new Set<() => void>() }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: backend.invoke,
  Channel: class {
    constructor(public onmessage: (event: AppUpdateProgress | RuntimeProgress) => void) {}
  },
}));
vi.mock("@tauri-apps/api/app", () => ({ getVersion: async () => "0.1.6" }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl:backend.openUrl }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_event: string, callback: () => void) => {
    backend.updateListeners.add(callback);
    return () => backend.updateListeners.delete(callback);
  },
}));
const initial = () => ({http:true,https:true,routerAvailable:true,apiKeyEnabled:false,keyExists:true,apiAvailable:true,info:{version:"1",build:"b1"},profiles:[{id:"qwen3.8-27b-8k",state:"loaded",path:"D:/model.gguf",size:10,configuredContext:8192,loadedContext:8192,modelContext:262144,meta:null},{id:"qwen3.8-27b-16k",state:"unloaded",path:"D:/model.gguf",size:10,configuredContext:16384,loadedContext:null,modelContext:262144,meta:null}]});
beforeEach(() => {
  localStorage.clear();
  backend.updateListeners.clear();
  backend.openUrl.mockReset().mockResolvedValue(undefined);
  localStorage.setItem("serverRoot","D:\\NMS-Fixture\\Server");localStorage.setItem("modelRoot","D:\\NMS-Fixture\\Models");
  backend.data=initial(); backend.invoke.mockReset();
  backend.invoke.mockImplementation(async (name:string, args:Record<string,string>) => {
    if(name==="check_runtime_update") return {currentBuild:12496,latestBuild:12496,updateAvailable:false,cudaUpdateAvailable:false,cudaDigest:"a".repeat(64)};
    if(name==="check_strata_update") return null;
    if(name==="get_strata_runtime_status") return {controlFound:false,controlVersion:null,directory:"D:/NMS-Test/Server/strata",profilesDirectory:"D:/NMS-Test/Server/strata/profiles"};
    if(name==="setup_options") return {available:false,serverRoot:"",modelRoot:""};
    if(name==="server_snapshot") return structuredClone(backend.data);
    if(name==="certificate_fingerprint") return "A".repeat(64);
    if(name==="export_certificate") return null;
    if(name==="renew_network_certificate") return "HTTPS-Zertifikat erneuert. Das neue öffentliche Zertifikat in verbundenen Clients hinterlegen.";
    if(name==="list_api_keys") return backend.data.keyExists?[{id:"id1",name:"Bisheriger Schlüssel"}]:[];
    if(name==="change_api_key") return "Schlüssel geändert";
    if(name==="get_startup_model"||name==="set_startup_model") return {profiles:["qwen3.8-27b-8k","qwen3.8-27b-16k"],selected:"qwen3.8-27b-8k"};
    if(name==="get_model_lifecycle") return {loadLastModel:true,idleMinutes:0};
    if(name==="set_model_lifecycle") return args.settings;
    if(name==="server_activity") return [];
    if(name==="get_log_retention") return {days:30,limitMiB:500,activeBytes:4096,archiveBytes:1048576,archiveFiles:1,retained:0};
    if(name==="api_activity") return [];
    if(name==="local_model_activity") return typeof backend.data.liveModelActivity === "boolean"
      ? {working:backend.data.liveModelActivity,rates:backend.data.liveTokenRates ?? [],phase:backend.data.liveModelPhase} : null;
    if(name==="gpu_activity") return {gpuPercent:12,vramUsedMiB:8192,vramTotalMiB:16384};
    if(name==="get_launch_context") return {serverRoot:"D:\\NMS-Fixture\\Server",autostart:false};
    if(name==="record_install_locations"||name==="set_tray_root"||name==="save_hf_token"||name==="remove_hf_token"||name==="open_readme") return null;
    if(name==="get_hf_token"||name==="take_tray_error"||name==="take_tray_stop") return null;
    if(name==="get_startup_preferences") return {appStart:false,serverStart:false,taskRegistered:false};
    if(name==="set_startup_preferences") return {...(args.preferences as unknown as Record<string,boolean>),taskRegistered:true};
    if(name==="model_storage") return {available:10737418240,total:107374182400};
    if(name==="prepare_model_removal") return {modelPath:"D:/model.gguf",profiles:["qwen3.8-27b-8k","qwen3.8-27b-16k"],files:["D:/model.gguf"]};
    if(name==="remove_model") return "Modell und zugehörige Profile entfernt.";
    if(name==="download_status") return [];
    if(name==="package_status") return [];
    if(name==="scan_model_files") return [{path:"D:\\NMS-Fixture\\Models\\new.gguf",size:400}];
    if(name==="preview_bulk_models") return {configSha256:"abc",plan:{add:[{path:"D:\\NMS-Fixture\\Models\\new.gguf",id:"new-8k",typeUnknown:true}],skipped:[{path:"D:\\NMS-Fixture\\Models\\other.gguf",reason:"Bereits als Profil vorhanden."}]}};
    if(name==="add_bulk_models") return "1 Modelle hinzugefügt";
    if(name==="search_huggingface") return {models:[{id:"publisher/example-GGUF",downloads:123}],nextCursor:null};
    if(name==="hub_details") return {id:"publisher/example-GGUF",revision:"a".repeat(40),gated:false,pipeline:"text-generation",card:{license:"apache-2.0"},tags:[],gguf:{architecture:"qwen",total:14000000000,context_length:32768},readme:"Test model card",files:[{path:"model-Q4_K_M.gguf",size:1024,sha256:"a".repeat(64)}],limitReached:false};
    if(name==="start_download") return "Download gestartet";
    if(name==="start_package_download") return "Paket gestartet";
    if(name==="create_local_profile"||name==="add_local_model") return "Modell hinzugefügt";
    if(name==="reconcile_auto_models") return [];
    if(name==="get_network_settings") return {localEnabled:true,lanEnabled:true,lanAddress:"10.42.0.10",httpPort:11111,httpsPort:11112,internalPort:11113};
    if(name==="set_network_settings") return "Netzwerkeinstellungen übernommen";
    if(name==="ensure_firewall_rules") return "Firewallregeln für das private Netzwerk wurden eingerichtet.";
    if(name==="network_diagnostics") return {ips:["10.42.0.10"],rules:[{name:"test",enabled:true,direction:"Inbound",action:"Allow",profile:"Private",port:"11112",remote:["10.42.0.130"]}]};
    if(name==="access_action") {if(args.action==="enable") backend.data.apiKeyEnabled=true; if(args.action==="disable") backend.data.apiKeyEnabled=false; return "Aktion abgeschlossen";}
    if(name==="server_action") {backend.data.http=args.action!=="stop";backend.data.https=args.action!=="stop";backend.data.routerAvailable=args.action!=="stop";return "Aktion abgeschlossen";}
    if(name==="model_action") return "Aktion abgeschlossen";
    if(name==="get_profile_settings") return {context:8192,gpuLayers:"99",temperature:null,maxTokens:null,reasoning:null,flashAttention:null,projector:null};
    if(name==="set_profile_settings") return "Modelleinstellungen gespeichert";
    throw Error(`Unexpected command: ${name}`);
  });
});
afterEach(() => {cleanup();vi.restoreAllMocks();});
const answerConfirmation=async(label:string)=>{await waitFor(()=>expect(document.querySelector(".confirm-modal[open]")).not.toBeNull());const dialog=document.querySelector(".confirm-modal[open]") as HTMLElement;fireEvent.click(within(dialog).getByRole("button",{name:label}));};

it("shows log usage, saves retention limits and confirms archive deletion", async () => {
  const fallback = backend.invoke.getMockImplementation()!;
  let logStatus = {days:30,limitMiB:500,activeBytes:4096,archiveBytes:1048576,archiveFiles:1,retained:0};
  backend.invoke.mockImplementation(async (name, args) => {
    if (name === "get_log_retention") return logStatus;
    if (name === "set_log_retention") return logStatus = {...logStatus, days:args.days, limitMiB:args.limitMib};
    if (name === "clear_log_archives") return logStatus = {...logStatus, archiveBytes:0, archiveFiles:0};
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button", {name:"Einstellungen"}));
  const logs = screen.getByRole("region", {name:"Protokolle"});
  const fields = within(logs);
  const days = await fields.findByDisplayValue("30");
  expect(fields.getByDisplayValue("500")).toBeTruthy();
  expect(fields.getByText(/4 KiB laufende Logs/)).toBeTruthy();
  fireEvent.change(days, {target:{value:"14"}});
  fireEvent.click(fields.getByRole("button", {name:"Log-Aufbewahrung übernehmen"}));
  await fields.findByText("Log-Aufbewahrung gespeichert.");
  expect(backend.invoke).toHaveBeenCalledWith("set_log_retention", {serverRoot:"D:\\NMS-Fixture\\Server",days:14,limitMib:500});
  const clear = fields.getByRole("button", {name:"Logarchive jetzt löschen"});
  fireEvent.click(clear);
  await answerConfirmation("Abbrechen");
  expect(backend.invoke).not.toHaveBeenCalledWith("clear_log_archives", expect.anything());
  fireEvent.click(clear);
  await answerConfirmation("Löschen");
  await fields.findByText("Logarchive gelöscht.");
  expect(fields.getByText(/4 KiB laufende Logs · 0 MiB Archive/)).toBeTruthy();
  expect(clear).toHaveProperty("disabled", true);
});

describe("API & Zugang", () => {
  it("edits profile management per key and saves only when confirmed",async()=>{
    const fallback=backend.invoke.getMockImplementation()!;
    let granted=false, advanced=false;
    backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
      if (name==="list_api_keys") return [
        {id:"id1",name:"Nemory",profileManagement:granted,advancedProfileManagement:advanced},
        {id:"id2",name:"Chat-Client",profileManagement:false},
      ];
      if (name==="change_api_key") {
        if (args.action.includes("advanced")) {
          advanced=args.action==="grant-advanced-profile-management";
          return "Erweiterte Profilverwaltung für diesen Schlüssel erlaubt.";
        }
        granted=args.action==="grant-profile-management";
        return granted?"Profilverwaltung für diesen Schlüssel erlaubt.":"Freigabe für Profilverwaltung entfernt.";
      }
      return fallback(name,args);
    });
    render(<App/>);
    fireEvent.click(await screen.findByRole("button",{name:"API & Zugang"}));
    const editKey=await screen.findByRole("button",{name:"Schlüssel Nemory bearbeiten"});
    fireEvent.click(editKey);
    let dialog=await screen.findByRole("dialog",{name:"Schlüssel bearbeiten"});
    let toggle=within(dialog).getByRole("switch",{name:"Profilverwaltung erlauben"});
    expect(toggle).toHaveProperty("checked",false);
    expect(within(dialog).getByText("Erlaubt diesem Schlüssel, über HTTPS die Kontextgröße eines Modellprofils zu speichern oder beim Laden einmalig zu überschreiben.")).toBeTruthy();
    fireEvent.click(toggle);
    fireEvent.click(within(dialog).getByRole("button",{name:"Abbrechen"}));
    expect(backend.invoke).not.toHaveBeenCalledWith("change_api_key",expect.anything());
    fireEvent.click(editKey);
    dialog=await screen.findByRole("dialog",{name:"Schlüssel bearbeiten"});
    toggle=within(dialog).getByRole("switch",{name:"Profilverwaltung erlauben"});
    expect(toggle).toHaveProperty("checked",false);
    fireEvent.click(toggle);
    fireEvent.click(within(dialog).getByRole("button",{name:"Speichern"}));
    await waitFor(()=>expect(screen.queryByRole("dialog",{name:"Schlüssel bearbeiten"})).toBeNull());
    expect(backend.invoke).toHaveBeenCalledWith("change_api_key",expect.objectContaining({action:"grant-profile-management",keyId:"id1"}));
    fireEvent.click(editKey);
    dialog=await screen.findByRole("dialog",{name:"Schlüssel bearbeiten"});
    toggle=within(dialog).getByRole("switch",{name:"Profilverwaltung erlauben"});
    expect(toggle).toHaveProperty("checked",true);
    fireEvent.click(toggle);
    fireEvent.click(within(dialog).getByRole("button",{name:"Speichern"}));
    await waitFor(()=>expect(screen.queryByRole("dialog",{name:"Schlüssel bearbeiten"})).toBeNull());
    expect(backend.invoke).toHaveBeenCalledWith("change_api_key",expect.objectContaining({action:"revoke-profile-management",keyId:"id1"}));
    fireEvent.click(editKey);
    dialog=await screen.findByRole("dialog",{name:"Schlüssel bearbeiten"});
    const extended=within(dialog).getByRole("switch",{name:"Erweiterte Profilverwaltung erlauben"});
    expect(extended).toHaveProperty("checked",false);
    fireEvent.click(extended);
    fireEvent.click(within(dialog).getByRole("button",{name:"Speichern"}));
    await waitFor(()=>expect(screen.queryByRole("dialog",{name:"Schlüssel bearbeiten"})).toBeNull());
    expect(backend.invoke).toHaveBeenCalledWith("change_api_key",expect.objectContaining({action:"grant-advanced-profile-management",keyId:"id1"}));
    fireEvent.click(editKey);
    dialog=await screen.findByRole("dialog",{name:"Schlüssel bearbeiten"});
    expect(within(dialog).getByRole("switch",{name:"Erweiterte Profilverwaltung erlauben"})).toHaveProperty("checked",true);
    expect(within(dialog).getByRole("switch",{name:"Profilverwaltung erlauben"})).toHaveProperty("checked",false);
    expect(backend.invoke).not.toHaveBeenCalledWith("server_action",expect.anything());
  });
  it("controls key mode and does not disclose the key", async () => {
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
    const enable=await screen.findByRole("button",{name:"Schlüssel aktivieren"});await waitFor(()=>expect(enable).not.toHaveProperty("disabled",true));
    fireEvent.click(enable);await answerConfirmation("Aktivieren"); await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("access_action",{serverRoot:"D:\\NMS-Fixture\\Server",action:"enable"}));
    const disable=await screen.findByRole("button",{name:"Schlüssel deaktivieren"});
    fireEvent.click(screen.getByRole("button",{name:"Kopieren"}));await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("change_api_key",{serverRoot:"D:\\NMS-Fixture\\Server",action:"copy",keyId:"id1",name:null}));
    await waitFor(()=>expect(disable).not.toHaveProperty("disabled",true)); fireEvent.click(disable);await answerConfirmation("Deaktivieren");
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("access_action",{serverRoot:"D:\\NMS-Fixture\\Server",action:"disable"}));
  });
  it("creates named keys and confirms removal",async()=>{
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
    fireEvent.change(await screen.findByLabelText("Name des neuen Schlüssels"),{target:{value:"Nemory"}});
    fireEvent.click(screen.getByRole("button",{name:"Schlüssel erstellen"}));await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("change_api_key",expect.objectContaining({action:"create",name:"Nemory"})));
    const remove=await screen.findByRole("button",{name:"Entfernen"});await waitFor(()=>expect(remove).not.toHaveProperty("disabled",true));fireEvent.click(remove);await answerConfirmation("Abbrechen");expect(backend.invoke).not.toHaveBeenCalledWith("change_api_key",expect.objectContaining({action:"remove"}));
  });
  it("saves independent local and LAN access settings", async()=>{
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
    const local=await screen.findByRole("checkbox",{name:/Zugriff auf diesem PC/});const lan=screen.getByRole("checkbox",{name:/Zugriff im privaten Netzwerk/});
    fireEvent.click(local);expect((local as HTMLInputElement).checked).toBe(false);expect((lan as HTMLInputElement).checked).toBe(true);
    fireEvent.click(screen.getByRole("button",{name:"Zugriff übernehmen"}));
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_network_settings",expect.objectContaining({settings:expect.objectContaining({localEnabled:false,lanEnabled:true})})));
  });
  it("sets firewall rules separately without restarting the server", async () => {
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
    fireEvent.click(await screen.findByRole("button",{name:"Windows-Firewall freigeben"}));
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("ensure_firewall_rules",{serverRoot:"D:\\NMS-Fixture\\Server"}));
    expect(backend.invoke).not.toHaveBeenCalledWith("set_network_settings",expect.anything());
    expect(await screen.findByText("Firewallregeln für das private Netzwerk wurden eingerichtet.")).toBeTruthy();
  });
  it("displays firewall diagnostics without claiming external reachability", async () => {
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
    fireEvent.click(screen.getByRole("button",{name:/Netzwerk & Firewall prüfen/}));
    expect(await screen.findByText(/10\.42\.0\.130/)).toBeTruthy();expect(screen.getByText(/Zugriff von außen separat testen/)).toBeTruthy();
  });
});
describe("Serversteuerung",()=>{
  it("starts and stops the owned server after confirmation",async()=>{
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});const stop=await screen.findByRole("button",{name:"Server stoppen"});fireEvent.click(stop);expect(await screen.findByRole("dialog",{name:"Server wirklich stoppen?"})).toBeTruthy();await answerConfirmation("Abbrechen");expect(backend.invoke).not.toHaveBeenCalledWith("server_action",expect.objectContaining({action:"stop"}));
    fireEvent.click(stop);await answerConfirmation("Server stoppen");
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("server_action",expect.objectContaining({action:"stop"})));
    const start=await screen.findByRole("button",{name:"Server starten"});fireEvent.click(start);
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("server_action",expect.objectContaining({action:"start"})));
  });
  it("cancels the centered confirmation with Escape without stopping the server",async()=>{
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(await screen.findByRole("button",{name:"Server stoppen"}));const dialog=await screen.findByRole("dialog",{name:"Server wirklich stoppen?"});
    fireEvent(dialog,new Event("cancel",{cancelable:true}));await waitFor(()=>expect(screen.queryByRole("dialog",{name:"Server wirklich stoppen?"})).toBeNull());expect(backend.invoke).not.toHaveBeenCalledWith("server_action",expect.objectContaining({action:"stop"}));
  });
  it("sends the selected model profile to the router",async()=>{
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});const select=await screen.findByRole("combobox");fireEvent.change(select,{target:{value:"qwen3.8-27b-16k"}});
    fireEvent.click(screen.getByRole("button",{name:"Laden"}));await answerConfirmation("Bestätigen");
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("model_action",expect.objectContaining({action:"load",model:"qwen3.8-27b-16k"})));
  });
  it("requests reasoning verification for the selected profile from My Models",async()=>{
    render(<App/>);
    fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
    fireEvent.click(await screen.findByRole("button",{name:"Reasoning prüfen"}));
    await answerConfirmation("Bestätigen");
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("model_action",
      expect.objectContaining({action:"load",model:"qwen3.8-27b-8k",verifyReasoning:true})));
  });
  it("uses the same confirmation for a stop requested from the notification area",async()=>{
    const previous=backend.invoke.getMockImplementation()!;let requested=true;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{if(name==="take_tray_stop"){const result=requested;requested=false;return result}return previous(name,args)});
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});expect(await screen.findByRole("dialog",{name:"Server wirklich stoppen?"})).toBeTruthy();await answerConfirmation("Abbrechen");expect(backend.invoke).not.toHaveBeenCalledWith("server_action",expect.objectContaining({action:"stop"}));
  });
});
describe("Monitoring",()=>{
 it("shows a busy refresh control until the monitoring data has been read", async () => {
  const prior = backend.invoke.getMockImplementation()!;
  const event = {requestId:"7a31eb3d-ad1d-48e8-b8c2-c0b1f181f162",time:"2026-12-10T12:00:00.000Z",
    endpoint:"/v1/chat/completions",model:"refreshed-model",state:"finished",protocol:"HTTP",status:200,durationMs:800};
  let finish: ((events: typeof event[]) => void) | undefined;
  render(<App/>);
  const monitoring = await screen.findByRole("button",{name:"Monitoring"});
  await act(async () => { fireEvent.click(monitoring); });
  backend.invoke.mockImplementation((name: string, args: Record<string,string>) => name === "api_activity"
    ? new Promise<typeof event[]>(resolve => { finish = resolve; })
    : prior(name,args));
  const refresh = screen.getByRole("button",{name:"Ansicht aktualisieren"});
  fireEvent.click(refresh);
  expect(finish).toBeDefined();
  expect(refresh).toHaveProperty("disabled",true);
  expect(refresh.getAttribute("aria-busy")).toBe("true");
  await act(async () => { finish?.([event]); });
  expect(refresh).toHaveProperty("disabled",false);
  expect(refresh.getAttribute("aria-busy")).toBe("false");
  expect(await screen.findByText(/refreshed-model/)).toBeTruthy();
 });

 it("shows individual requests and opens their existing diagnostics",async()=>{
  const prior=backend.invoke.getMockImplementation()!;
  const activeId="7a31eb3d-ad1d-48e8-b8c2-c0b1f181f162";
  const requestId="36cb15f4-4612-44e4-b1ed-0c1eaa9b814f";
  backend.data.gatewayStartedAt="2026-12-10T11:00:00.000Z";
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="api_activity"?[
    {requestId:activeId,time:"2026-12-10T12:01:00.000Z",endpoint:"/v1/chat/completions",
      state:"started",protocol:"HTTP",status:null,durationMs:0},
    {requestId,time:"2026-12-10T12:00:00.000Z",endpoint:"/v1/chat/completions",model:"qwen3.8-27b-8k",
      state:"finished",protocol:"HTTPS",status:200,durationMs:800,inputTokens:110,outputTokens:20},
  ]:prior(name,args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Monitoring"}));
  fireEvent.click(screen.getByRole("button",{name:"Anfragen"}));
  expect(within(await screen.findByRole("table",{name:"Laufende Vorgänge"})).getByText("Chat")).toBeTruthy();
  const done=within(await screen.findByRole("table",{name:"Abgeschlossene Vorgänge"}));
  expect(done.getByText("qwen3.8-27b-8k")).toBeTruthy();
  fireEvent.click(done.getByRole("button",{name:"Anfragedetails"}));
  expect((screen.getByRole("searchbox",{name:"Anfrage-ID suchen"}) as HTMLInputElement).value).toBe(requestId);
  expect(screen.getByText(requestId)).toBeTruthy();
 });

 it("links a recent model request to its details and moves hardware out of the overview",async()=>{
  const existing=backend.invoke.getMockImplementation()!;
  const requestId="36cb15f4-4612-44e4-b1ed-0c1eaa9b814f";
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="api_activity"?[{
    requestId, model:"qwen3.8-27b-8k", time:"2026-12-10T12:00:00.000Z",
    endpoint:"/v1/chat/completions", state:"finished", protocol:"HTTP", status:200, durationMs:1000,
    inputTokens:124, outputTokens:12, cachedInputTokens:100,
  }]:existing(name,args));
  render(<App/>);
  await screen.findByRole("heading",{name:"Serverübersicht"});
  expect(screen.queryByRole("region",{name:"Systemstatus"})).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"Monitoring"}));
  expect(await screen.findByText("136 / 8.192 Token")).toBeTruthy();
  expect(within(screen.getByRole("region",{name:"Prompt-Cache"})).getByText("100")).toBeTruthy();
  fireEvent.click(await screen.findByRole("button",{name:/Chat.*HTTP.*124 Eingabe-Token/}));
  expect((screen.getByRole("searchbox",{name:"Anfrage-ID suchen"}) as HTMLInputElement).value).toBe(requestId);
  expect(screen.getByText(requestId)).toBeTruthy();
  expect(screen.queryByRole("region",{name:"Systemstatus"})).toBeNull();
 });

 it("shows GPU use and filtered request status without showing chat contents",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="api_activity"?[{time:"2026-11-18T12:00:00.000Z",endpoint:"/v1/chat/completions",state:"finished",protocol:"HTTPS",status:200,durationMs:1500}]:name==="server_activity"?["Modellbearbeitung beendet"]:previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Monitoring"}));
  expect(await within(screen.getByRole("region",{name:"Systemstatus"})).findByText("12 %")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Anfragen & Logs"}));
  expect(await screen.findByText(/Übertragung beendet \(HTTP 200\)/)).toBeTruthy();expect(screen.getByText("Modellbearbeitung beendet")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Ereignisse filtern"),{target:{value:"api"}});expect(screen.queryByText("Modellbearbeitung beendet")).toBeNull();expect(screen.getByText(/Übertragung beendet \(HTTP 200\)/)).toBeTruthy();
 });

 it("shows redacted HTTP and tool-call diagnostics in expandable request details",async()=>{
  const existing=backend.invoke.getMockImplementation()!;
  const requestId="36cb15f4-4612-44e4-b1ed-0c1eaa9b814f";
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="api_activity"?[{
    time:"2026-11-30T20:42:06.580Z",startedAt:"2026-11-30T20:42:06.012Z",endpoint:"/v1/chat/completions",
    state:"finished",method:"POST",protocol:"HTTPS",status:500,upstreamStatus:500,durationMs:568,requestId,
    errorOrigin:"upstream",errorCode:"upstream_response_parse_error",roles:["assistant","tool"],toolResults:1,
  }]:existing(name,args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Monitoring"}));
  fireEvent.click(screen.getByRole("button",{name:"Anfragen & Logs"}));
  expect(await screen.findByText(/Backend konnte die Modellausgabe nicht parsen/)).toBeTruthy();
  const request = screen.getByText("POST /v1/chat/completions");
  expect(within(request.parentElement!).getByText("568 ms")).toBeTruthy();
  fireEvent.click(screen.getByText("Anfragedetails"));
  expect(screen.getByText(requestId)).toBeTruthy();
  expect(screen.getByText("HTTP-Status des Backends")).toBeTruthy();
  expect(screen.getByText("assistant → tool")).toBeTruthy();
  expect(screen.getByText("2026-11-30T20:42:06.580Z")).toBeTruthy();
 });
 it("finds each request by API ID and copies it with independent HTTP and stream outcomes",async()=>{
  const existing=backend.invoke.getMockImplementation()!;
  const correlationId="86cdec91-7f6d-4c7a-b291-94ebbe2a7923";
  const request = (requestId:string,status:number,streamOutcome?:string,errorCode?:string) => ({
    time:"2026-12-01T10:56:24.393Z",endpoint:"/v1/chat/completions",state:"finished",
    protocol:"HTTPS",status,durationMs:349,model:"fixture-model",requestId,correlationId,streamOutcome,errorCode,
  });
  const fixtures=[
    request("34ed53bf-c0f3-4848-bdae-5258fafb5440",200,"completed"),
    request("2e075590-758f-476a-bdd0-61a7ba6efc58",200,"completed"),
    request("8d295b9b-0f65-4150-88ef-27b47e7fa247",200,"failed","upstream_response_parse_error"),
    request("6a27beb1-57a6-48e4-b526-de63b4603d1a",500,undefined,"upstream_response_parse_error"),
  ];
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="api_activity")return args.requestId ? fixtures.filter(entry=>entry.requestId===args.requestId) : fixtures.slice(1,3);
    if(name==="copy_request_id")return;
    return existing(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Monitoring"}));
  fireEvent.click(screen.getByRole("button",{name:"Anfragen & Logs"}));
  const search=await screen.findByRole("searchbox",{name:"Anfrage-ID suchen"});
  for(const entry of fixtures) {
    fireEvent.change(search,{target:{value:entry.requestId.toUpperCase()}});
    await screen.findByText(entry.requestId);
    expect(screen.getAllByText("Anfragedetails")).toHaveLength(1);
    expect(screen.getByText(correlationId)).toBeTruthy();
    expect(within(screen.getByRole("heading", {name:"Verarbeitung"}).parentElement!).getByText("349 ms")).toBeTruthy();
    expect(screen.getByText(String(entry.status),{exact:true})).toBeTruthy();
    if(entry.streamOutcome==="failed") {
      expect(screen.getByText("Stream-Ausgang")).toBeTruthy();
      expect(screen.getByText("Fehlgeschlagen",{exact:true})).toBeTruthy();
    }
    fireEvent.click(screen.getByRole("button",{name:"Anfrage-ID kopieren"}));
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("copy_request_id",{requestId:entry.requestId}));
  }
  expect(backend.invoke).toHaveBeenCalledWith("api_activity",expect.objectContaining({requestId:fixtures[0].requestId}));
  expect(backend.invoke).toHaveBeenCalledWith("api_activity",expect.objectContaining({requestId:fixtures[3].requestId}));
  fireEvent.click(screen.getByRole("button", {name:"Suche leeren"}));
  expect(search).toHaveProperty("value", "");
  expect(document.activeElement).toBe(search);
 });
});
describe("Allgemeine Einstellungen",()=>{
 it("suppresses the webview context menu throughout the app without blocking keyboard shortcuts",async()=>{
  const {container}=render(<App/>);await screen.findByRole("button",{name:"Übersicht"});expect(fireEvent.contextMenu(container.querySelector('main')!)).toBe(false);
  fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));const input=screen.getByPlaceholderText(/Modelle suchen/);
  expect(fireEvent.contextMenu(input)).toBe(false);expect(fireEvent.keyDown(input,{key:"c",ctrlKey:true})).toBe(true);
 });
 it("does not expose the decorative logo as a downloadable or draggable image",async()=>{
  const {container}=render(<App/>);await screen.findByRole("button",{name:"Übersicht"});const logo=container.querySelector('.brand-logo');expect(logo?.tagName.toLowerCase()).toBe('svg');
  expect(fireEvent.contextMenu(logo!)).toBe(false);expect(fireEvent.dragStart(logo!)).toBe(false);
 });
 it("changes the model directory only in settings without moving existing files",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));expect(await screen.findByLabelText("Modellordner (in Einstellungen ändern)")).toHaveProperty("readOnly",true);
  fireEvent.click(screen.getByRole("button",{name:"Einstellungen"}));
  const modelForm=screen.getByRole("form",{name:"Modellordner"});
  const serverForm=screen.getByRole("form",{name:"Serververzeichnis"});
  expect(within(modelForm).getByRole("button",{name:"Modellordner übernehmen"})).toHaveProperty("type","submit");
  fireEvent.change(within(serverForm).getByLabelText("Serververzeichnis"),{target:{value:"D:\\Neuer Ordner"}});
  fireEvent.change(within(modelForm).getByLabelText("Modellordner"),{target:{value:"E:\\Andere Modelle"}});
  backend.invoke.mockClear();
  fireEvent.submit(modelForm);
  await waitFor(()=>expect(localStorage.getItem("modelRoot")).toBe("E:\\Andere Modelle"));
  expect(backend.invoke).toHaveBeenCalledWith("record_install_locations",{modelRoot:"E:\\Andere Modelle"});
  expect(backend.invoke).not.toHaveBeenCalledWith("set_tray_root",expect.anything());
  fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));expect(screen.getByLabelText("Modellordner (in Einstellungen ändern)")).toHaveProperty("value","E:\\Andere Modelle");
 });


 it("switches between the default and a custom model folder while the server is stopped",async()=>{
  const defaultFolder="C:\\ProgramData\\Nemory Model Server\\models";
  const customFolder="D:\\NMS-Fixture\\Models";
  localStorage.setItem("modelRoot",defaultFolder);
  backend.data={...backend.data,routerAvailable:false,apiAvailable:false,profiles:[]};
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="scan_model_files")return [{path:args.modelRoot+"\\"+(args.modelRoot===defaultFolder?"default.gguf":"custom.gguf"),size:5}];
    return previous(name,args);
  });
  const view=render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  expect(await screen.findByText(defaultFolder+"\\default.gguf")).toBeTruthy();
  for(const [root,file,oldFile] of [[customFolder,"custom.gguf",defaultFolder+"\\default.gguf"],[defaultFolder,"default.gguf",customFolder+"\\custom.gguf"]]){
    fireEvent.click(screen.getByRole("button",{name:"Einstellungen"}));
    fireEvent.change(screen.getByRole("textbox",{name:"Modellordner"}),{target:{value:root}});
    fireEvent.click(screen.getByRole("button",{name:"Modellordner übernehmen"}));
    await waitFor(()=>expect(localStorage.getItem("modelRoot")).toBe(root));
    expect(screen.queryByRole("dialog")).toBeNull();
    fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));
    expect(screen.getByLabelText("Modellordner (in Einstellungen ändern)")).toHaveProperty("value",root);
    expect(await screen.findByText(root+"\\"+file)).toBeTruthy();
    expect(screen.queryByText(oldFile)).toBeNull();
    expect(screen.getByRole("button",{name:root+"\\"+file+" zum Server hinzufügen"})).toHaveProperty("disabled",false);
  }
  view.unmount();
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  expect(screen.getByLabelText("Modellordner (in Einstellungen ändern)")).toHaveProperty("value",defaultFolder);
 });

 it("allows recovery of a missing server folder when no startup task is registered",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="get_startup_preferences"?{appStart:false,serverStart:false,taskRegistered:false,taskPresent:false,configAvailable:false}:previous(name,args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const submit=screen.getByRole("button",{name:"Serververzeichnis übernehmen"});
  await waitFor(()=>expect(submit).toHaveProperty("disabled",false));
  fireEvent.change(screen.getByRole("textbox",{name:"Serververzeichnis"}),{target:{value:"E:\\Eingerichteter Server"}});
  fireEvent.click(submit);
  await waitFor(()=>expect(localStorage.getItem("serverRoot")).toBe("E:\\Eingerichteter Server"));
 });
 it("shows an invalid server folder next to that form",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="set_tray_root"&&args.serverRoot==="D:\\Neuer Ordner")throw "Serververzeichnis ist nicht gültig.";
    return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const form=screen.getByRole("form",{name:"Serververzeichnis"});
  const submit=within(form).getByRole("button",{name:"Serververzeichnis übernehmen"});
  await waitFor(()=>expect(submit).not.toHaveProperty("disabled",true));
  const input=within(form).getByLabelText("Serververzeichnis");
  fireEvent.change(input,{target:{value:"D:\\Neuer Ordner"}});
  fireEvent.click(submit);
  expect((await within(form).findByRole("alert")).textContent).toContain("launcher.ps1");
  expect(input.getAttribute("aria-invalid")).toBe("true");
  expect(within(screen.getByRole("form",{name:"Modellordner"})).queryByRole("alert")).toBeNull();
  expect(localStorage.getItem("serverRoot")).toBe("D:\\NMS-Fixture\\Server");
  expect(localStorage.getItem("modelRoot")).toBe("D:\\NMS-Fixture\\Models");
  fireEvent.change(input,{target:{value:"E:\\Eingerichteter Server"}});
  expect(within(form).queryByRole("alert")).toBeNull();
  fireEvent.click(submit);
  await waitFor(()=>expect(localStorage.getItem("serverRoot")).toBe("E:\\Eingerichteter Server"));
  expect(localStorage.getItem("modelRoot")).toBe("D:\\NMS-Fixture\\Models");
 });
 it("saves independent autostart options and protected Hugging Face token",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Einstellungen"}));const server=await screen.findByRole("checkbox",{name:"Modellserver bei Windows-Anmeldung starten"});fireEvent.click(server);expect(screen.getByRole("checkbox",{name:"App bei Windows-Anmeldung öffnen"})).toHaveProperty("checked",false);
  fireEvent.click(screen.getByRole("button",{name:"Autostart übernehmen"}));await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_startup_preferences",{serverRoot:"D:\\NMS-Fixture\\Server",preferences:{appStart:false,serverStart:true}}));
  fireEvent.change(screen.getByLabelText(/Hugging-Face-Token/),{target:{value:"hf_test_secret"}});fireEvent.click(screen.getByRole("button",{name:"Token speichern"}));await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("save_hf_token",{serverRoot:"D:\\NMS-Fixture\\Server",token:"hf_test_secret"}));expect(JSON.stringify(localStorage)).not.toContain("hf_test_secret");
 });
});
describe("Modellkatalog",()=>{
 it("shows free space and removes the model only after confirming the exact files and profiles",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));
  expect(await screen.findByText(/10.00 GiB von 100.00 GiB/)).toBeTruthy();
  fireEvent.click(await screen.findByRole("button",{name:"Modell löschen"}));
  const warning=await screen.findByRole("dialog",{name:"Modell endgültig löschen?"});expect(warning.textContent).toContain("qwen3.8-27b-16k");expect(warning.textContent).toContain("D:/model.gguf");await answerConfirmation("Abbrechen");expect(backend.invoke).not.toHaveBeenCalledWith("remove_model",expect.anything());
  await waitFor(()=>expect(screen.getByRole("button",{name:"Modell löschen"})).not.toHaveProperty("disabled",true));fireEvent.click(screen.getByRole("button",{name:"Modell löschen"}));await answerConfirmation("Modell löschen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("remove_model",expect.objectContaining({id:"qwen3.8-27b-8k",expected:expect.objectContaining({profiles:["qwen3.8-27b-8k","qwen3.8-27b-16k"]})})));
 });
 it("offers to remove the profile when its model file has already been deleted",async()=>{
  const old=backend.invoke.getMockImplementation()!;
  const id="qwen3.8-27b-8k";
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="server_snapshot"){
    const snapshot=initial();
    return {...snapshot,profiles:[{...snapshot.profiles[0],fileMissing:true,state:"unloaded"}]};
   }
   if(name==="prepare_model_removal")return {modelPath:"D:/model.gguf",profiles:[id],files:[]};
   return old(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  fireEvent.click(await screen.findByRole("button",{name:"Profil entfernen"}));
  const dialog=await screen.findByRole("dialog",{name:"Verwaistes Profil entfernen?"});
  expect(dialog.textContent).toContain("Nur der Profileintrag");
  fireEvent.click(within(dialog).getByRole("button",{name:"Profil entfernen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("remove_model",expect.objectContaining({id,expected:expect.objectContaining({files:[]})})));
 });
 it("keeps the Hugging Face token in settings for this session and sends it for model details",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));
  expect(screen.queryByLabelText(/Hugging-Face-Token/)).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"Einstellungen"}));
  fireEvent.change(screen.getByLabelText(/Hugging-Face-Token/),{target:{value:"session-test-token"}});
  fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));
  fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"example"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  fireEvent.click(await screen.findByRole("button",{name:/publisher\/example-GGUF/}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("hub_details",{repo:"publisher/example-GGUF",hfToken:"session-test-token"}));
  expect(JSON.stringify(localStorage)).not.toContain("session-test-token");
 });
 it("suggests Qwen results when the user searches for gwen3",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="search_huggingface"?(args.query==="gwen3"?{models:[],nextCursor:null}:{models:[{id:"Qwen/Qwen3-GGUF",pipeline_tag:"text-generation"}],nextCursor:null}):previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"gwen3"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  expect(await screen.findByText(/Keine Treffer für „gwen3“/)).toBeTruthy();expect(screen.getByRole("button",{name:/Qwen\/Qwen3-GGUF/})).toBeTruthy();expect(backend.invoke).toHaveBeenCalledWith("search_huggingface",{query:"qwen3",task:null,author:null,sort:"downloads",cursor:null});
 });
 it("starts one package with all detected parts and the selected vision file",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="hub_details")return {id:"publisher/example-GGUF",revision:"a".repeat(40),gated:false,pipeline:"image-text-to-text",card:null,tags:[],gguf:null,readme:null,limitReached:false,files:[{path:"variant/model-Q4_K_M-00001-of-00002.gguf",size:100,sha256:"a".repeat(64)},{path:"variant/model-Q4_K_M-00002-of-00002.gguf",size:100,sha256:"b".repeat(64)},{path:"mmproj-F16.gguf",size:30,sha256:"c".repeat(64)},{path:"mmproj-Q8.gguf",size:20,sha256:"d".repeat(64)}]};return previous(name,args)
  });
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"example"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));fireEvent.click(await screen.findByRole("button",{name:/publisher\/example-GGUF/}));
  const button=await screen.findByRole("button",{name:"Modellpaket herunterladen"});const toggle=screen.getByRole("button",{name:/Dateien und Optionen anzeigen/});expect(toggle.getAttribute("aria-expanded")).toBe("false");expect(screen.queryByText(/Vision-Zusatz: mmproj-F16/)).toBeNull();expect(screen.queryByRole("combobox",{name:"Vision-Zusatzdatei für Download"})).toBeNull();
  fireEvent.click(toggle);expect(screen.getByRole("button",{name:/Dateien und Optionen ausblenden/}).getAttribute("aria-expanded")).toBe("true");expect(screen.getByRole("combobox",{name:"Vision-Zusatzdatei für Download"})).toHaveProperty("value","");fireEvent.change(screen.getByRole("combobox",{name:"Vision-Zusatzdatei für Download"}),{target:{value:"mmproj-Q8.gguf"}});fireEvent.click(screen.getByRole("button",{name:/Dateien und Optionen ausblenden/}));expect(screen.queryByRole("combobox",{name:"Vision-Zusatzdatei für Download"})).toBeNull();expect(screen.getByText(/Vision-Zusatz: mmproj-Q8/)).toBeTruthy();fireEvent.click(button);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_package_download",expect.objectContaining({repo:"publisher/example-GGUF",modelFile:"variant/model-Q4_K_M-00001-of-00002.gguf",projectorFile:"mmproj-Q8.gguf",hfToken:null})));await waitFor(()=>{const persisted=localStorage.getItem("nmsPackagePlan");expect(persisted).toBeTruthy();expect(persisted).not.toContain("hfToken");});
 });
 it("offers only verified external n-gram tables for an otherwise incomplete GGUF package",async()=>{
  const repo="publisher/example-GGUF";
  const revision="a".repeat(40);
  const modelFile="Model-Q4_K_M-00001-of-00002.gguf";
  const table="ngram/Model-ngram-Q8_0.gguf";
  const unrelated="ngram/Another-ngram-BF16.gguf";
  const previous=backend.invoke.getMockImplementation()!;
  let resolveHeader!:(plan:{required:boolean;tables:string[]})=>void;
  const header=new Promise(resolve=>{resolveHeader=resolve;});
  backend.invoke.mockImplementation(async(name,args)=>{
   if(name==="hub_details")return {id:repo,revision,gated:false,pipeline:"text-generation",card:null,
    tags:[],gguf:null,readme:null,limitReached:false,files:[modelFile,table,unrelated].map(path=>({path,size:100,sha256:"a".repeat(64)}))};
   if(name==="inspect_hub_ple")return header;
   return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Modellkatalog"}));
  fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"example"}});
  fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  fireEvent.click(await screen.findByRole("button",{name:new RegExp(repo)}));
  const download=await screen.findByRole("button",{name:"Modellpaket herunterladen"}) as HTMLButtonElement;
  expect(download.disabled).toBe(true);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("inspect_hub_ple",{repo,revision,modelFile,hfToken:null}));
  await act(async()=>resolveHeader({required:true,tables:[table]}));
  await waitFor(()=>expect(download.disabled).toBe(false));
  fireEvent.click(download);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_package_download",expect.objectContaining({modelFile,externalWeights:[table]})));
 });
 it("offers the saved package after restarting the app without storing the HF token",async()=>{
  const plan={repo:"publisher/example-GGUF",revision:"a".repeat(40),modelFile:"model-Q4_K_M.gguf",projectorFile:null,modelRoot:"D:\\NMS-Fixture\\Models",serverRoot:"D:\\NMS-Fixture\\Server"};localStorage.setItem("nmsPackagePlan",JSON.stringify(plan));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Downloads"}));fireEvent.click(await screen.findByRole("button",{name:"Paket fortsetzen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_package_download",expect.objectContaining({...plan,hfToken:null})));await waitFor(()=>{const persisted=localStorage.getItem("nmsPackagePlan");expect(persisted).toBeTruthy();expect(persisted).not.toContain("hfToken");});
 });
 it("offers llama.cpp for a verified Strata package and requests no file transfers", async()=>{
  const plan={repo:"publisher/example-GGUF",revision:"a".repeat(40),modelFile:"model-Q4_K_M.gguf",projectorFile:null,
    externalWeights:["ngram/model-ple.gguf"],strataProfile:true,verifiedFiles:true,modelRoot:"D:\\NMS-Fixture\\Models",serverRoot:"D:\\NMS-Fixture\\Server"};
  localStorage.setItem("nmsPackagePlan",JSON.stringify([plan]));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Downloads"}));
  fireEvent.click(await screen.findByRole("button",{name:"Mit llama.cpp einrichten"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_package_download",expect.objectContaining({
    repo:plan.repo,revision:plan.revision,externalWeights:plan.externalWeights,strataProfile:false,existingOnly:true,
  })));
 });
 it("explains quantization and does not call a regular GGUF a proven model",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"example"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));fireEvent.click(await screen.findByRole("button",{name:/publisher\/example-GGUF/}));
  expect(await screen.findByText(/Q4_K_M: Häufig/)).toBeTruthy();expect(screen.getByText(/Einzeldatei · ungeprüft/)).toBeTruthy();expect(screen.getByText(/Die Dateien sind oft verschiedene/).textContent).toContain("eine passende Einzeldatei auswählen");
 });
 it("opens and saves settings only for the selected profile after confirmation",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));const gear=await screen.findByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"});fireEvent.click(gear);
  expect(await screen.findByRole("dialog",{name:"Modelleinstellungen"})).toBeTruthy();
  const context=await screen.findByLabelText("Kontextgröße in Token");
  expect(screen.getByLabelText("Rechenblöcke auf der GPU (GPU layers)")).toHaveProperty("value","99");
  expect(screen.queryByLabelText("Nachdenken (Reasoning)")).toBeNull();
  fireEvent.change(context,{target:{value:"4096"}});fireEvent.change(screen.getByLabelText("GPU-Nutzung"),{target:{value:"auto"}});
  expect(screen.queryByLabelText("Rechenblöcke auf der GPU (GPU layers)")).toBeNull();
  expect(screen.getByText(/Die API-ID enthält 8K/)).toBeTruthy();fireEvent.change(screen.getByLabelText("Temperatur"),{target:{value:"0.4"}});fireEvent.change(screen.getByLabelText("Maximale Antwortlänge"),{target:{value:"100"}});
  fireEvent.click(screen.getByRole("button",{name:"Speichern"}));await answerConfirmation("Abbrechen");expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
  fireEvent.click(screen.getByRole("button",{name:"Speichern"}));await answerConfirmation("Bestätigen");await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({id:"qwen3.8-27b-8k",expected:expect.objectContaining({context:8192,gpuLayers:"99"}),settings:expect.objectContaining({context:4096,gpuLayers:"auto",temperature:0.4,maxTokens:100})})));
 });
 it("shows both runtimes in the model library and resets only the Strata overrides", async () => {
   const base=initial();
   backend.data={...base,profiles:[{...base.profiles[0],runtime:"strata"},base.profiles[1]]};
   const previous=backend.invoke.getMockImplementation()!;
   const runConfig="D:/NMS-Test/Server/strata/profiles/model.json";
   backend.invoke.mockImplementation(async(name,args)=>{
     const value=await previous(name,args);
     return name==="get_profile_settings" ? {...value,strata:{runConfig,context:4096,parallel:2,env:{},options:{kv:"int8"}}} : value;
   });
   render(<App/>);
   fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
   expect(await screen.findByRole("button",{name:/qwen3\.8-27b.*Strata/})).toBeTruthy();
   expect(screen.getByRole("button",{name:/qwen3\.8-27b.*llama\.cpp/})).toBeTruthy();
   fireEvent.click(screen.getByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));
   const form=within(await screen.findByRole("dialog",{name:"Modelleinstellungen"}));
   expect(form.getByLabelText("Strata KV-Cache")).toHaveProperty("value","int8");
   fireEvent.click(form.getByRole("button",{name:"Auf Modell-/Serverstandard setzen"}));
   expect(form.getByLabelText("Strata KV-Cache")).toHaveProperty("value","");
   expect(form.queryByDisplayValue(runConfig)).toBeNull();
   fireEvent.click(form.getByRole("button",{name:"Speichern"}));
   await answerConfirmation("Bestätigen");
   await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({
     settings:expect.objectContaining({context:8192,gpuLayers:"99",strata:{runConfig,env:{},options:{}}}),
   })));
 });
 it("selects large contexts and downloads the required draft pack before saving DFlash2", async () => {
   const base=initial();
   backend.data={...base,profiles:[{...base.profiles[0],runtime:"strata"},base.profiles[1]]};
   const previous=backend.invoke.getMockImplementation()!;
   const runConfig="D:/NMS-Test/Server/strata/profiles/model.json";
   let finishDownload: (()=>void)|undefined;
   backend.invoke.mockImplementation(async(name,args)=>{
     if(name==="strata_profile_features") return {family:"qwen4-35b-a3b",dflash2:false,dflash2Supported:true,mtp:true,loop:true,
       vision:true,visionDevice:true,resourceProfiles:true,defaults:{}};
     if(name==="estimate_strata_memory") return {context:32768,vramGiB:12,ramGiB:14,freeVramGiB:14,freeRamGiB:16,ssd:false,pleGiB:20};
     if(name==="prepare_strata_dflash2") return new Promise<void>(resolve=>{finishDownload=resolve;});
     const value=await previous(name,args);
     return name==="get_profile_settings" ? {...value,strata:{runConfig,parallel:2,env:{},options:{},server:{mtp:true,loop:true}}} : value;
   });
   render(<App/>);
   fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
   fireEvent.click(await screen.findByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));
   const form=within(await screen.findByRole("dialog",{name:"Modelleinstellungen"}));
   const aboveModel=form.getByRole("button",{name:"512K"});
   expect(aboveModel.getAttribute("data-above-model")).toBe("true");
   fireEvent.click(aboveModel);
   expect(form.getByLabelText("Kontextgröße in Token")).toHaveProperty("value","524288");
   fireEvent.click(form.getByRole("button",{name:"1 Mio."}));
   expect(form.getByLabelText("Kontextgröße in Token")).toHaveProperty("value","1048576");
   fireEvent.click(form.getByRole("button",{name:"32K"}));
   expect(form.getByLabelText("Kontextgröße in Token")).toHaveProperty("value","32768");
   const drafting=form.getByRole("combobox",{name:"Vorausraten"});
   const dflash=within(drafting).getByRole("option",{name:"DFlash2"});
   expect(drafting).toHaveProperty("value","mtp");
   expect(dflash).toHaveProperty("disabled",true);
   fireEvent.change(form.getByLabelText("Parallele Anfragen"),{target:{value:"1"}});
   await waitFor(()=>expect(dflash).toHaveProperty("disabled",false));
   fireEvent.change(drafting,{target:{value:"dflash2"}});
   fireEvent.change(form.getByLabelText("DFlash2-Mindestvertrauen"),{target:{value:"0.35"}});
   fireEvent.change(form.getByRole("combobox",{name:/^Vision/}),{target:{value:"cpu"}});
   fireEvent.click(form.getByRole("checkbox",{name:"Kontext nach freiem Speicher wählen"}));
   expect(await form.findByText(/32.768 Token · ca. 12 GiB VRAM/)).toBeTruthy();
   fireEvent.click(form.getByText("Erweiterte Strata-Einstellungen"));
   const thinking=form.getByLabelText("Nachdenken bei Anthropic-Anfragen");
   expect(within(thinking).getByRole("option",{name:"Nur auf Anfrage"})).toBeTruthy();
   fireEvent.click(form.getByRole("button",{name:"Speichern"}));
   await answerConfirmation("Bestätigen");
   expect(await form.findByRole("progressbar",{name:"DFlash2-Paket wird geprüft …"})).toBeTruthy();
   expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
   await act(async()=>finishDownload?.());
   await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({
     settings:expect.objectContaining({strata:{runConfig,context:32768,parallel:1,vision:"cpu",env:{},
       options:{"draft-conf":"0.35"},server:{automatic_context:true,drafting:"dflash2",loop:false}}}),
   })));
 });
 it("offers hardware recommendations only after opting in and applies one only to the draft", async () => {
  const previous = backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async (name:string, args:Record<string,string>) => {
    if (name === "get_profile_settings") return {...await previous(name,args), temperature:0.4, maxTokens:1024, ramBudgetMib:4096};
    if (name === "get_gpu_configuration") return {settings:{workers:[
      {backend:"cuda",device:"CUDA0"},{backend:"vulkan",device:"Vulkan1"},
    ]},devices:[],errors:[]};
    if (name === "suggest_profile_presets") return {state:"ready", presets:(args.draft as unknown as {gpuSlot:number}).gpuSlot === 2 ? [
      {id:"balanced",context:16384,q8:false,placement:"shared",needsRecheck:false,ramMiB:2900,vramMiB:null},
    ] : [
      {id:"compact",context:8192,q8:false,placement:"gpu",needsRecheck:false,ramMiB:850,vramMiB:6200},
      {id:"long",context:131072,q8:true,placement:"automatic",needsRecheck:true,ramMiB:2600,vramMiB:6500},
    ]};
    return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button", {name:"Meine Modelle"}));
  fireEvent.click(await screen.findByRole("button", {name:"Einstellungen für qwen3.8-27b-8k"}));
  const form = within(await screen.findByRole("dialog", {name:"Modelleinstellungen"}));
  const toggle = form.getByRole("switch", {name:"Hardware-Empfehlungen"});
  expect(toggle).toHaveProperty("checked",false);
  expect(backend.invoke).not.toHaveBeenCalledWith("suggest_profile_presets",expect.anything());
  fireEvent.click(toggle);
  await form.findByRole("button", {name:"Mehr Kontext übernehmen"});
  expect(form.getByText(/131\.072 Token/)).toBeTruthy();
  expect(form.getByLabelText("Kontextgröße in Token")).toHaveProperty("value","8192");
  expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
  expect(form.getByRole("button", {name:"Kompakt übernehmen"})).toBeTruthy();
  expect(form.getByText("Aktuell wenig freier Speicher. Beim Laden wird erneut geprüft.")).toBeTruthy();
  expect(backend.invoke).toHaveBeenCalledWith("suggest_profile_presets",expect.objectContaining({
    id:"qwen3.8-27b-8k", draft:expect.objectContaining({gpuSlot:1,gpuLayers:"99",ramBudgetMib:4096}),
  }));
  const gpu = form.getByLabelText(/Grafikkarte für dieses Profil/);
  fireEvent.change(gpu, {target:{value:"2"}});
  expect(form.queryByRole("button", {name:"Mehr Kontext übernehmen"})).toBeNull();
  await form.findByRole("button", {name:"Ausgewogen übernehmen"});
  expect(backend.invoke).toHaveBeenCalledWith("suggest_profile_presets",expect.objectContaining({
    draft:expect.objectContaining({gpuSlot:2}),
  }));
  fireEvent.change(gpu, {target:{value:"1"}});
  const apply = await form.findByRole("button", {name:"Mehr Kontext übernehmen"});
  fireEvent.click(apply);
  expect(form.getByLabelText("Kontextgröße in Token")).toHaveProperty("value","131072");
  expect(form.getByLabelText("Temperatur")).toHaveProperty("value","0.4");
  expect(form.getByLabelText("Rechenblöcke auf der GPU (GPU layers)")).toHaveProperty("value","99");
  expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
  fireEvent.click(form.getByRole("button", {name:"Speichern"}));
  await answerConfirmation("Bestätigen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({
    id:"qwen3.8-27b-8k",
    settings:expect.objectContaining({context:131072,cacheTypeK:"q8_0",cacheTypeV:"q8_0",flashAttention:"on",
      gpuLayers:"99",ramBudgetMib:4096,temperature:0.4,maxTokens:1024}),
  })));
 });
 it("saves runtime-dependent MoE options and independent KV types for an unloaded profile",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="get_profile_runtime_options")return {available:true,fields:["cpuMoeLayers","batchSize","speculativeType"],
      cacheTypeK:["f16","q8_0"],cacheTypeV:["f16"],speculativeTypes:["none","draft-mtp"]};
    if(name==="model_metadata")return {gguf:{"general.architecture":"test","test.expert_count":32}};
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));
  const dialog=within(await screen.findByRole("dialog",{name:"Modelleinstellungen"}));
  fireEvent.click(dialog.getByText("Erweitert"));
  fireEvent.change(await dialog.findByLabelText("MoE-Schichten mit Experten auf der CPU"),{target:{value:"3"}});
  expect(dialog.queryByLabelText("Dichte FFN-Schichten auf der CPU")).toBeNull();
  fireEvent.change(dialog.getByLabelText("KV-Cache für Schlüssel (K)"),{target:{value:"q8_0"}});
  const valueCache=dialog.getByLabelText("KV-Cache für Werte (V)");
  expect(within(valueCache).queryByRole("option",{name:"q8_0"})).toBeNull();
  fireEvent.change(valueCache,{target:{value:"f16"}});
  fireEvent.change(dialog.getByLabelText("Methode für spekulatives Decoding"),{target:{value:"draft-mtp"}});
  fireEvent.click(dialog.getByRole("button",{name:"Speichern"}));
  await answerConfirmation("Bestätigen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({
    settings:expect.objectContaining({cacheTypeK:"q8_0",cacheTypeV:"f16",tuning:{cpuMoeLayers:3,speculativeType:"draft-mtp"}}),
  })));
 });
 it("applies the context preset and passes optional generation and KV cache overrides", async () => {
  render(<App/>);
  fireEvent.click(await screen.findByRole("button", {name:"Meine Modelle"}));
  fireEvent.click(await screen.findByRole("button", {name:"Einstellungen für qwen3.8-27b-8k"}));
  const dialog = await screen.findByRole("dialog", {name:"Modelleinstellungen"});
  const form = within(dialog);
  fireEvent.click(form.getByRole("button", {name:"16K"}));
  expect(form.getByLabelText("Kontextgröße in Token")).toHaveProperty("value","16384");
  expect(form.getByRole("button", {name:"16K"}).getAttribute("aria-pressed")).toBe("true");
  fireEvent.change(form.getByLabelText("Speicherverwaltung"), {target:{value:"manual"}});
  fireEvent.change(form.getByLabelText("GPU-Nutzung"), {target:{value:"auto"}});
  fireEvent.change(form.getByLabelText("VRAM freihalten (GiB)"), {target:{value:"1.5"}});
  fireEvent.change(form.getByLabelText("RAM-Budget (GiB)"), {target:{value:"6"}});
  fireEvent.change(form.getByLabelText("Dateizugriff"), {target:{value:"mmap"}});
  const promptCache = form.getByLabelText("Prompt-Cache im RAM");
  expect(within(promptCache).getByRole("option",{name:"8 GiB"})).toBeTruthy();
  fireEvent.change(promptCache,{target:{value:"custom"}});
  fireEvent.change(form.getByLabelText("Eigene Größe (MiB)"),{target:{value:"12288"}});
  fireEvent.click(form.getByLabelText("Cache beim Modellwechsel sichern"));
  fireEvent.change(form.getByLabelText("Dateilimit für diesen Cache"),{target:{value:"512"}});
  fireEvent.change(form.getByLabelText("Top-P"), {target:{value:"0.88"}});
  fireEvent.change(form.getByLabelText("Wiederholungsstrafe"), {target:{value:"1.12"}});
  fireEvent.click(form.getByText("Erweitert"));
  fireEvent.change(form.getByLabelText("Top-K"), {target:{value:"20"}});
  fireEvent.change(form.getByLabelText("Min-P"), {target:{value:"0.03"}});
  fireEvent.change(form.getByLabelText("Zufallsstartwert (Seed)"), {target:{value:"42"}});
  fireEvent.change(form.getByLabelText("Kontextspeicher (KV-Cache)"), {target:{value:"q8"}});
  fireEvent.change(form.getByLabelText("Flash Attention"), {target:{value:"off"}});
  fireEvent.click(form.getByRole("button", {name:"Speichern"}));
  expect(form.getByRole("alert").textContent).toContain("benötigt Flash Attention");
  expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
  fireEvent.change(form.getByLabelText("Flash Attention"), {target:{value:"auto"}});
  fireEvent.click(form.getByRole("button", {name:"Speichern"}));
  await answerConfirmation("Bestätigen");
  await waitFor(() => expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({
    id:"qwen3.8-27b-8k",
    settings:expect.objectContaining({
      context:16384, topP:0.88, topK:20, minP:0.03, repeatPenalty:1.12, seed:42,
      cacheTypeK:"q8_0", cacheTypeV:"q8_0", flashAttention:"auto",
      fitTargetMib:1536, ramBudgetMib:6144, loadMode:"mmap", gpuLayers:"auto",
      promptCacheMib:12288, savePromptCache:true, promptCacheDiskMib:512,
    }),
  })));
 });

 it("confirms profile and global cache removal separately",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="prompt_cache_action")return {limitMiB:5120,totalBytes:1024**2,profileCount:1,
      profiles:[{id:"qwen3.8-27b-8k",bytes:1024**2,path:"Z:/Models/.nms-prompt-cache/qwen3.8-27b-8k"}]};
   return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  const clearAll=await screen.findByRole("button",{name:"Alle Caches löschen"});
  fireEvent.click(screen.getByRole("button",{name:"Cache löschen"}));
  await answerConfirmation("Löschen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("prompt_cache_action",expect.objectContaining({action:"clear",id:"qwen3.8-27b-8k"})));
  fireEvent.click(clearAll);
  await answerConfirmation("Löschen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("prompt_cache_action",expect.objectContaining({action:"clear",id:null})));
  fireEvent.click(screen.getByRole("button",{name:"Einstellungen"}));
  fireEvent.change(await screen.findByLabelText("Gesamtlimit für Cache-Dateien"),{target:{value:"10240"}});
  fireEvent.click(screen.getByRole("button",{name:"Cache-Gesamtlimit speichern"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("prompt_cache_action",expect.objectContaining({action:"limit",limitMib:10240})));
 });

 it("resets only the draft, preserves a projector, and can cancel without saving",async()=>{
  const prev=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="get_profile_settings"?{context:8192,gpuLayers:"99",temperature:0.6,maxTokens:100,reasoning:"on",flashAttention:"off",projector:"D:/NMS-Fixture/Models/mmproj.gguf"}:prev(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));fireEvent.click(await screen.findByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));expect(await screen.findByRole("dialog",{name:"Modelleinstellungen"})).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:/Auf Modell-\/Serverstandard setzen/}));expect(screen.getByLabelText("Kontextgröße in Token")).toHaveProperty("value","0");expect(screen.getByLabelText("Temperatur")).toHaveProperty("value","");expect(screen.getByLabelText("Vision-Zusatzdatei")).toHaveProperty("value","D:/NMS-Fixture/Models/mmproj.gguf");
  fireEvent.click(screen.getByRole("button",{name:"Abbrechen"}));expect(screen.queryByRole("dialog",{name:"Modelleinstellungen"})).toBeNull();expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
 });
 it("hides unconfirmed Reasoning and closes the modal with Escape",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));fireEvent.click(await screen.findByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));const dialog=await screen.findByRole("dialog",{name:"Modelleinstellungen"});
  expect(screen.queryByLabelText("Nachdenken (Reasoning)",{selector:"select"})).toBeNull();
  fireEvent(dialog,new Event("cancel",{cancelable:true}));expect(screen.queryByRole("dialog",{name:"Modelleinstellungen"})).toBeNull();expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
 });
 it("displays and saves only the current profile's confirmed Reasoning levels",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="server_snapshot"){
    const snapshot=initial();
    return {...snapshot,profiles:snapshot.profiles.map((profile,index)=>index?profile:{...profile,confirmedCapabilities:{
      reasoning:{parameter:"reasoning_effort",options:["none","low","medium","xhigh"],default:"xhigh"},
    }})};
   }
   return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  expect(await screen.findByText("Aus, Niedrig, Mittel, Sehr hoch · Standard: Sehr hoch")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));
  const dialog=await screen.findByRole("dialog",{name:"Modelleinstellungen"});
  const select=within(dialog).getByLabelText<HTMLSelectElement>("Nachdenken (Reasoning)",{selector:"select"});
  expect(Array.from(select.options,option=>option.label)).toEqual(["Automatisch","Aus","Niedrig","Mittel","Sehr hoch"]);
  fireEvent.change(select,{target:{value:'"low"'}});
  fireEvent.click(screen.getByRole("button",{name:"Speichern"}));
  await answerConfirmation("Bestätigen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({settings:expect.objectContaining({reasoningDefault:"low"})})));
 });
 it("keeps the newest selected model when detail requests finish out of order",async()=>{
  const previous=backend.invoke.getMockImplementation()!;const replies:Record<string,(v:unknown)=>void>={};
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="search_huggingface")return {models:[{id:"publisher/first"},{id:"publisher/second"}],nextCursor:null};
   if(name==="hub_details")return new Promise(resolve=>{replies[args.repo]=resolve});return previous(name,args);
  });
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"publisher"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  fireEvent.click(await screen.findByRole("button",{name:/publisher\/first/}));fireEvent.click(screen.getByRole("button",{name:/publisher\/second/}));
  const info=(id:string)=>({id,revision:"a".repeat(40),gated:false,pipeline:"text-generation",card:null,tags:[],gguf:null,readme:null,files:[],limitReached:false});
  replies["publisher/second"](info("publisher/second"));expect(await screen.findByRole("heading",{name:"publisher/second"})).toBeTruthy();
  replies["publisher/first"](info("publisher/first"));await waitFor(()=>expect(screen.queryByRole("heading",{name:"publisher/first"})).toBeNull());
 });
 it("shows local GGUF metadata and keeps the model list in a labelled scroll region",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="model_metadata"?{gguf:{"general.name":"Qwen Beispiel","general.architecture":"qwen","general.base_model.0.organization":"Qwen","general.size_label":"27B","qwen.context_length":32768},source:null}:previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));expect(await screen.findByText("Qwen Beispiel")).toBeTruthy();expect(screen.getByText("Qwen")).toBeTruthy();expect(screen.getByText(/27B · GGUF-Größenangabe/)).toBeTruthy();expect(screen.getByRole("region",{name:/Meine Modelle – scrollbar/})).toBeTruthy();
 });
 it("uses the Orca filename when the gateway and GGUF return a source precision label",async()=>{
  const model="Qwen4-35B-A3B-RP-Uncensored-OrcaRCO";
  const file=model+"-IQ3_XXS.gguf";
  const id="qwen4-35b-a3b-rp-uncensored-orcarco-iq3_xxs-strata";
  backend.data.profiles=[{...initial().profiles[0],id,path:"D:/models/"+file,
    runtime:"strata",displayName:"Bf16_Src",quantization:"IQ3_XXS"}];
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async (name,args)=>name==="model_metadata"
    ? {gguf:{"general.name":"Bf16_Src"},source:null}
    : previous(name,args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  expect(await screen.findByRole("heading",{name:model+" · IQ3_XXS"})).toBeTruthy();
  expect(await screen.findByText("Modellname (Dateiname)")).toBeTruthy();
  expect(screen.getAllByText(file).length).toBeGreaterThan(0);
  expect(screen.getAllByText(id,{selector:".facts b"}).length).toBeGreaterThan(0);
  expect(screen.queryByText("Bf16_Src",{exact:false})).toBeNull();
 });
 it("shows a spinner while reading local capability metadata and settles when the read fails", async () => {
  const previous = backend.invoke.getMockImplementation()!;
  let rejectMetadata: (error: Error) => void = () => {};
  backend.invoke.mockImplementation(async (name, args) => name === "model_metadata"
    ? new Promise((_, reject) => {rejectMetadata = reject;}) : previous(name, args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  const detail = await screen.findByRole("region",{name:/Meine Modelldetails/});
  expect(detail.querySelector('[role="status"]')?.textContent).toBe("Wird geprüft …");
  expect(detail.querySelector('.badge-progress svg')).toBeTruthy();
  expect(screen.queryByText("Tool-Aufrufe: Unbekannt")).toBeNull();
  rejectMetadata(new Error("Datei nicht lesbar"));
  expect(await within(detail).findByText("JSON-Schema: Laufzeitabhängig")).toBeTruthy();
  expect(within(detail).queryByText(/Weitere Fähigkeiten ohne Angaben/)).toBeNull();
  expect(within(detail).queryByText("Tool-Aufrufe: Unbekannt")).toBeNull();
  expect(detail.querySelector('.badge-progress')).toBeNull();
 });
 it("shows Hugging Face badges for a downloaded model without visiting the catalog", async () => {
  const previous=backend.invoke.getMockImplementation()!;
  const repo="test/local-model";
  const revision="a".repeat(40);
  backend.invoke.mockImplementation(async (name,args)=>{
    if(name==="model_metadata")return {gguf:{},template:{reasoning:true},source:{repo,revision,pipeline:null,tags:[]}};
    if(name==="hub_capability_cards")return [{readme:"Supports tool calling.\nReasoning: Supported."}];
    return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  const detail=screen.getByRole("region",{name:/Meine Modelldetails/});
  expect((await within(detail).findByText("Tool-Aufrufe: Unterstützt · Laut Modellkarte")).title).toContain("Hugging-Face-Modellkarte");
  expect(within(detail).queryByText(/Reasoning:/)).toBeNull();
  expect(within(detail).queryByText("Audio-Ausgabe: Unbekannt")).toBeNull();
  expect(within(detail).queryByText(/Weitere Fähigkeiten ohne Angaben/)).toBeNull();
  expect(backend.invoke).toHaveBeenCalledWith("hub_capability_cards",{models:[{repo,revision}]});
 });
 it("passes the selected Hub task filter to search",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));
  fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"qwen"}});
  fireEvent.change(screen.getByLabelText("Modelltyp filtern"),{target:{value:"feature-extraction"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("search_huggingface",{query:"qwen",task:"feature-extraction",author:null,sort:"downloads",cursor:null}));
 });
 it("loads the next page for the original search, removes duplicates, and stops at the end",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="search_huggingface"?(args.cursor?{models:[{id:"publisher/one"},{id:"publisher/two"}],nextCursor:null}:{models:[{id:"publisher/one"}],nextCursor:"next-page"}):previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"qwen"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  const more=await screen.findByRole("button",{name:"Mehr laden"});fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"other"}});fireEvent.click(more);
  expect(await screen.findByRole("button",{name:/publisher\/two/})).toBeTruthy();expect(screen.getAllByRole("button",{name:/publisher\/one/})).toHaveLength(1);expect(screen.queryByRole("button",{name:"Mehr laden"})).toBeNull();
  expect(backend.invoke).toHaveBeenCalledWith("search_huggingface",{query:"qwen",task:null,author:null,sort:"downloads",cursor:"next-page"});
 });
 it("combines the catalog filters using revision-specific model cards on each loaded page", async () => {
  const previous = backend.invoke.getMockImplementation()!;
  const sha = "1".repeat(40);
  const first = ["supported", "unsupported", "unknown"].map(name => ({id:`test/${name}`,sha,baseModelRepo:name === "supported" ? "original/base" : undefined}));
  const next = {id:"test/next",sha};
  const baseModel = {repo:"original/base",readme:"Supports tool calling.\nThis model supports controlling thinking behavior via reasoning_effort and preserve_thinking.\nVision: Yes.",tags:[]};
  let finishSearch: (page: unknown) => void = () => {};
  backend.invoke.mockImplementation(async (name, args) => {
   if (name === "search_huggingface") return args.cursor ? {models:[next],nextCursor:null} : new Promise(resolve => {finishSearch=resolve;});
   if (name === "hub_capability_cards") return args.models.map(({repo}: {repo:string}) => ({
    "test/supported":{readme:null,baseModel},
    "test/unsupported":{readme:"This model does not support tool calling."},
    "test/next":{readme:"Supports tool calling.\nReasoning: Not supported."},
   }[repo] ?? null));
   if (name === "hub_details") return {id:args.repo,revision:sha,pipeline:"text-generation",readme:null,baseModel,files:[]};
   return previous(name, args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Modellkatalog"}));
  fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  expect(screen.getByText("Suchergebnisse werden geladen …").querySelector("svg")).toBeTruthy();
  finishSearch({models:first,nextCursor:"next"});
  expect(await screen.findByRole("button",{name:/test\/unknown/})).toBeTruthy();
  expect(backend.invoke.mock.calls.some(([name]) => name === "hub_capability_cards")).toBe(false);
  const tools=screen.getByRole("switch",{name:"Tool-Aufrufe"});
  const reasoning=screen.getByRole("switch",{name:"Reasoning"});
  const vision=screen.getByRole("switch",{name:"Vision"});
  expect([tools,reasoning,vision].every(control=>!(control as HTMLInputElement).checked)).toBe(true);
  fireEvent.click(tools);
  expect(await screen.findByText("Tool-Aufrufe: Unterstützt · Laut Basismodell")).toBeTruthy();
  expect(screen.queryByRole("button",{name:/test\/unknown/})).toBeNull();
  fireEvent.click(reasoning);
  fireEvent.click(vision);
  expect(await screen.findByText("Reasoning: Unterstützt · Laut Basismodell")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Mehr laden"}));
  await waitFor(()=>expect(screen.queryByRole("button",{name:"Mehr laden"})).toBeNull());
  expect(screen.queryByRole("button",{name:/test\/next/})).toBeNull();
  fireEvent.click(reasoning);
  expect(screen.queryByRole("button",{name:/test\/next/})).toBeNull();
  fireEvent.click(vision);
  expect(await screen.findByRole("button",{name:/test\/next/})).toBeTruthy();
  expect(screen.queryByText("Reasoning: Nicht unterstützt")).toBeNull();
  fireEvent.click(tools);
  expect(screen.getByText("Tool-Aufrufe: Nicht unterstützt · Laut Modellkarte")).toBeTruthy();
  expect(screen.getByRole("button",{name:/test\/unknown/})).toBeTruthy();
  expect(screen.queryByText("Tool-Aufrufe: Unbekannt")).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:/test\/supported/}));
  expect(await screen.findByText("JSON-Schema: Laufzeitabhängig")).toBeTruthy();
  expect(within(screen.getByRole("region",{name:/Modelldetails/})).getByText("Reasoning: Unterstützt · Laut Basismodell")).toBeTruthy();
 });
 it.each([
  {language:"de",catalog:"Modellkatalog",search:"Suchen",details:/Modelldetails/,link:"Auf Hugging Face öffnen",tools:"Tool-Aufrufe",failure:"Hugging Face konnte im Browser nicht geöffnet werden."},
  {language:"en",catalog:"Model Catalog",search:"Search",details:/Model details/,link:"Open on Hugging Face",tools:"Tool calls",failure:"Hugging Face could not be opened in the browser."},
 ])("opens the selected repository in the standard browser ($language)", async ({language,catalog,search,details,link,tools,failure}) => {
  localStorage.setItem("nmsAppLanguage",language);
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:catalog}));
  for (const name of ["Reasoning",tools,"Vision"]) expect(screen.getByRole("switch",{name})).toBeTruthy();
  expect(screen.queryByRole("link",{name:link})).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:search}));
  fireEvent.click(await screen.findByRole("button",{name:/publisher\/example-GGUF/}));
  const repository=await within(screen.getByRole("region",{name:details})).findByRole("link",{name:link});
  expect(repository.getAttribute("href")).toBe("https://huggingface.co/publisher/example-GGUF");
  fireEvent.click(repository);
  expect(backend.openUrl).toHaveBeenCalledWith("https://huggingface.co/publisher/example-GGUF");
  backend.openUrl.mockRejectedValueOnce(new Error("shell unavailable"));
  fireEvent.click(repository);
  expect(await screen.findByText(failure)).toBeTruthy();
 });
 it("opens a full repository ID directly through the search button",async()=>{
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Modellkatalog"}));
  fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"publisher/example-GGUF"}});
  fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  expect(await screen.findByRole("link",{name:"Auf Hugging Face öffnen"})).toBeTruthy();
  expect(backend.invoke).toHaveBeenCalledWith("hub_details",{repo:"publisher/example-GGUF",hfToken:null});
  expect(backend.invoke.mock.calls.some(([name])=>name==="search_huggingface")).toBe(false);
 });
 it("keeps the results and allows a retry if loading another page fails",async()=>{
  const previous=backend.invoke.getMockImplementation()!;let attempts=0;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name!=="search_huggingface")return previous(name,args);
   if(!args.cursor)return {models:[{id:"publisher/one"}],nextCursor:"cursor-1"};
   if(++attempts===1)throw new Error("Verbindung unterbrochen");
   return {models:[{id:"publisher/two"}],nextCursor:null};
  });
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"qwen"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  fireEvent.click(await screen.findByRole("button",{name:"Mehr laden"}));expect(await screen.findByText(/Weitere Ergebnisse konnten nicht geladen werden/)).toBeTruthy();expect(screen.getByRole("button",{name:/publisher\/one/})).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Mehr laden"}));expect(await screen.findByRole("button",{name:/publisher\/two/})).toBeTruthy();expect(screen.queryByText(/Weitere Ergebnisse konnten nicht geladen werden/)).toBeNull();
 });
 it("sends the publisher and sort filters with the search",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));
  fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"qwen"}});
  fireEvent.change(screen.getByLabelText("Herausgeber filtern"),{target:{value:"Qwen"}});
  fireEvent.change(screen.getByLabelText("Ergebnisse sortieren"),{target:{value:"likes"}});
  fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("search_huggingface",{query:"qwen",task:null,author:"Qwen",sort:"likes",cursor:null}));
 });
 it("does not offer a known embedding file as chat",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="scan_model_files"?[{path:"D:\\NMS-Fixture\\Models\\embed.gguf",size:100,modelTask:"feature-extraction"}]:previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));expect(await screen.findByText(/Embeddings · Hugging Face/)).toBeTruthy();expect(screen.getByRole("button",{name:/zum Server hinzufügen/i})).toHaveProperty("disabled",true);
 });
 it.each([false,true])("keeps supplemental files out of the add-model list (main file: %s)", async hasModel => {
  const previous = backend.invoke.getMockImplementation()!;
  const projector = "D:\\NMS-Fixture\\Models\\Vision\\mmproj-F16.gguf";
  const orphan = "D:\\NMS-Fixture\\Models\\Extra\\MMPROJ-Q8.gguf";
  const primary = "D:\\NMS-Fixture\\Models\\Vision\\model.gguf";
  const files = [projector, orphan, ...(hasModel ? [primary] : [])];
  backend.invoke.mockImplementation(async (name,args) => name === "scan_model_files"
    ? files.map(path => ({path,size:100})) : previous(name,args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  const addButton = hasModel ? await screen.findByRole("button",{name:`${primary} zum Server hinzufügen`}) : null;
  if (!addButton) expect(await screen.findByText("Keine weiteren GGUF-Dateien gefunden.")).toBeTruthy();
  for (const file of [projector, orphan]) expect(screen.queryByText(file)).toBeNull();
  if (addButton) {
    fireEvent.click(addButton);
    const picker = screen.getByRole("combobox",{name:"Vision-Zusatzdatei (optional)"});
    expect(within(picker).getByRole("option",{name:projector})).toBeTruthy();
    expect(picker).toHaveProperty("value","");
  }
 });
 it("shows sourced model details and starts a selected verified download",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));
  fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"example"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  fireEvent.click(await screen.findByRole("button",{name:/publisher\/example-GGUF/}));
  expect(await screen.findByText("apache-2.0")).toBeTruthy();
  expect(screen.queryByText(/Weitere Fähigkeiten ohne Angaben/)).toBeNull();
  expect(screen.queryByText("Tool-Aufrufe: Unbekannt")).toBeNull();
  expect(screen.queryByText("Server-Kompatibilität ungeprüft")).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"Download"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_download",expect.objectContaining({repo:"publisher/example-GGUF",file:"model-Q4_K_M.gguf",modelRoot:"D:\\NMS-Fixture\\Models",serverRoot:"D:\\NMS-Fixture\\Server"})));
 });
 it("shows sourced catalog capability hints in search and details",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  const repo="test/multimodal";
  const hubTemplate={vision:true,tools:true,reasoning:true};
  backend.invoke.mockImplementation(async(name,args)=>{
    if(name==="search_huggingface")return {models:[{id:repo,sha:"a".repeat(40),hubTemplate}],nextCursor:null};
    if(name==="hub_details")return {id:repo,revision:"a".repeat(40),pipeline:null,tags:[],hubTemplate,
      readme:"| JSON schema | Supported |\n### ASR (audio → text)\n### TTS (text → audio)",files:[]};
    return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Modellkatalog"}));
  fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  const result=await screen.findByRole("button",{name:/test\/multimodal/});
  expect(within(result).getByText("Reasoning: Unterstützt · Laut Chat-Vorlage")).toBeTruthy();
  fireEvent.click(result);
  const detail=screen.getByRole("region",{name:/Modelldetails/});
  expect(await within(detail).findByText("Reasoning: Unterstützt · Laut Chat-Vorlage")).toBeTruthy();
  for(const name of ["Bildeingabe (Vision)","Tool-Aufrufe","JSON-Schema","Audio-Eingabe","Audio-Ausgabe"]){
    expect(await within(detail).findByText(text=>text.startsWith(name+": Unterstützt"))).toBeTruthy();
  }
 });
 it("shows a sourced base-model type and hides unknown catalog capabilities", async () => {
  const previous = backend.invoke.getMockImplementation()!;
  const repo = "publisher/gguf";
  backend.invoke.mockImplementation(async (name,args) => {
   if (name === "search_huggingface") return {models:[{id:repo}],nextCursor:null};
   if (name === "hub_details") return {id:repo,revision:"a".repeat(40),pipeline:null,tags:[],readme:null,files:[],
    baseModel:{repo:"original/base",pipeline:"text-generation",readme:"Supports tool calling.",tags:[]}};
   return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Modellkatalog"}));
  fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  fireEvent.click(await screen.findByRole("button",{name:/publisher\/gguf/}));
  const detail = screen.getByRole("region",{name:/Modelldetails/});
  expect(await within(detail).findByText("Textgenerierung / LLM · Laut Basismodell")).toBeTruthy();
  expect(within(detail).getByText("Tool-Aufrufe: Unterstützt · Laut Basismodell")).toBeTruthy();
  expect(within(detail).queryByText(/Weitere Fähigkeiten ohne Angaben/)).toBeNull();
  expect(within(detail).queryByText("Reasoning: Unbekannt")).toBeNull();
  expect(within(detail).getByText("JSON-Schema: Laufzeitabhängig")).toBeTruthy();
  expect(within(detail).queryByText("Unbekannt")).toBeNull();
 });
 it("shows automatic registration without asking for profile fields",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{if(name==="download_status")return [{id:"r/f",repo:"a/b",file:"model.gguf",status:"complete",downloaded:100,total:100,message:"SHA-256 geprüft. Modell automatisch hinzugefügt: model-8k",target:"D:/NMS-Fixture/Models/a/b/model.gguf"}];return previous(name,args)});
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Downloads"}));
  fireEvent.click(await screen.findByText("Abgeschlossene Downloads (1)"));
  expect(await screen.findByText(/Modell automatisch hinzugefügt/)).toBeTruthy();expect(screen.queryByLabelText("API-Profil-ID")).toBeNull();expect(screen.queryByRole("button",{name:/Profil anlegen/})).toBeNull();
 });
 it.each([
  {packageDownload:false,status:"downloading",showsSpeed:true},
  {packageDownload:true,status:"downloading",showsSpeed:true},
  {packageDownload:true,status:"verifying",showsSpeed:false},
  {packageDownload:false,status:"paused",showsSpeed:false},
 ])("shows throughput next to transferred size for $status (package: $packageDownload)",async({packageDownload,status,showsSpeed})=>{
  const previous=backend.invoke.getMockImplementation()!;
  const repo="a/b", file="model.gguf";
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="download_status")return [{id:"file-1",packageFile:packageDownload,repo,file,status,downloaded:1024**3,total:2*1024**3,
    bytesPerSecond:2.5*1024**2,message:"",target:"D:/NMS-Fixture/Models/a/b/model.gguf"}];
   if(name==="package_status"&&packageDownload)return [{id:"package-1",repo,modelRoot:"D:/NMS-Fixture/Models",modelFile:file,status,currentFile:file,transferId:"file-1",completed:0,total:1,message:""}];
   return previous(name,args);
  });
  render(<App/>);
  await screen.findByRole("button",{name:"Übersicht"});
  fireEvent.click(screen.getByRole("button",{name:"Downloads"}));
  const progress=await screen.findByText(/1\.00 GiB \/ 2\.00 GiB/);
  if(showsSpeed)expect(progress.textContent).toContain("2,5 MiB/s");
  else expect(progress.textContent).not.toContain("MiB/s");
 });
 it("labels the checksum verification speed on the package progress bar", async () => {
  const previous = backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async (name: string, args: Record<string,string>) => {
   if (name === "package_status") return [{
    id:"package-1", repo:"a/b", modelRoot:"C:/test-models", modelFile:"model.gguf",
    currentFile:"model.gguf", status:"verifying", completed:0, total:1, message:"",
    verificationRead:1024**3, verificationTotal:2*1024**3, verificationBytesPerSecond:64*1024**2,
   }];
   return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Downloads"}));
  expect(await screen.findByText(/1\.00 GiB \/ 2\.00 GiB · Prüftempo 64 MiB\/s/)).toBeTruthy();
  expect(screen.getByRole("progressbar",{name:"Prüft SHA-256"})).toHaveProperty("value",1024**3);
 });
 it("shows both package transfers and pauses only the selected package",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  const entries=["a","b"].map((id,index)=>({
    id,repo:"test/"+id,modelRoot:"D:/NMS-Fixture/Models",modelFile:"same.gguf",currentFile:"same.gguf",
    transferId:"file-"+id,status:"downloading",completed:0,total:1,message:"",
    bytes:(index+1)*1024**3,
  }));
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="package_status")return entries;
    if(name==="download_status")return entries.map(job=>({id:job.transferId,repo:job.repo,file:job.modelFile,
      status:job.status,packageFile:true,downloaded:job.bytes,total:4*1024**3}));
    if(name==="pause_package")return null;
    return previous(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Downloads"}));
  expect(await screen.findByText("1.00 GiB / 4.00 GiB")).toBeTruthy();
  expect(screen.getByText("2.00 GiB / 4.00 GiB")).toBeTruthy();
  const second=screen.getByRole("heading",{name:"test/b"}).closest(".access-card") as HTMLElement;
  fireEvent.click(within(second).getByRole("button",{name:"Paket pausieren"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("pause_package",{id:"b",cancel:false}));
  expect(backend.invoke).not.toHaveBeenCalledWith("pause_package",{id:"a",cancel:false});
 });
 it("shows saved profiles and allows editing with the server stopped",async()=>{
  const snapshot=initial();
  backend.data={...snapshot,http:false,https:false,routerAvailable:false,apiAvailable:false,
    profiles:snapshot.profiles.map(profile=>({...profile,state:"unloaded",loadedContext:null}))};
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Meine Modelle"}));
  expect(await screen.findByText("Gespeicherte Profile und lokale GGUF-Dateien.")).toBeTruthy();
  expect(await screen.findByRole("button",{name:"Laden"})).toHaveProperty("disabled",true);
  fireEvent.click(screen.getByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));
  const settings = within(await screen.findByRole("dialog",{name:"Modelleinstellungen"}));
  expect(settings.getByText("Die Einstellungen werden beim nächsten Serverstart übernommen.")).toBeTruthy();
  fireEvent.click(settings.getByRole("button",{name:"16K"}));
  fireEvent.click(settings.getByRole("button",{name:"Speichern"}));
  expect(await screen.findByText(/Sie gelten ab dem nächsten Serverstart/)).toBeTruthy();
  await answerConfirmation("Bestätigen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({
    id:"qwen3.8-27b-8k",settings:expect.objectContaining({context:16384}),
  })));
  expect(backend.invoke).not.toHaveBeenCalledWith("server_action",expect.anything());
 });
 it("offers resuming and discarding a paused download",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  const pending={repo:"a/b",revision:"a".repeat(40),file:"model.gguf",target:"D:/NMS-Fixture/Models/a/b/model.gguf",downloaded:10,total:100,resumable:true,partialExists:true,metadataExists:true,finalExists:false};
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="download_status")return [{...pending,id:"r/f",status:"paused",message:""}];
   if(name==="pending_downloads")return [pending];
   if(name==="discard_pending_download")return "Verworfen";
   return previous(name,args);
  });
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Downloads"}));
  const resume=await screen.findByRole("button",{name:"Fortsetzen"});fireEvent.click(resume);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_download",expect.objectContaining({repo:"a/b",file:"model.gguf"})));
  fireEvent.click(screen.getByRole("button",{name:"Downloadrest verwerfen"}));await answerConfirmation("Bestätigen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("discard_pending_download",{modelRoot:"D:\\NMS-Fixture\\Models",expected:pending}));
 });
 it("shows a recovered orphan after restart and no generic token warning",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  const orphan={repo:null,revision:null,file:"broken.gguf",target:"D:/NMS-Fixture/Models/a/b/broken.gguf",
    downloaded:10,total:null,resumable:false,partialExists:true,metadataExists:false,finalExists:false};
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>
    name==="pending_downloads"?[orphan]:previous(name,args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Downloads"}));
  expect(await screen.findByText("Downloadrest kann nicht fortgesetzt werden.")).toBeTruthy();
  expect(screen.getByRole("button",{name:"Downloadrest verwerfen"})).toHaveProperty("disabled",false);
  expect(screen.queryByRole("button",{name:"Fortsetzen"})).toBeNull();
  expect(screen.queryByText(/Hugging-Face-Token/)).toBeNull();
 });
 it("omits an EAGLE3 auxiliary file from local model candidates",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{if(name==="scan_model_files")return [{path:"D:\\NMS-Fixture\\Models\\eagle3-gpt-oss-20b-BF16.gguf",size:100}];return previous(name,args)});
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));expect(await screen.findByText("Keine weiteren GGUF-Dateien gefunden.")).toBeTruthy();expect(screen.queryByRole("button",{name:/eagle3.*zum Server hinzufügen/i})).toBeNull();
 });
 it("adds a local profile while the server is stopped",async()=>{
  backend.data={...initial(),routerAvailable:false,apiAvailable:false,profiles:[]};
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));
  expect(await screen.findByText(/Zum Laden hinzugefügter Modelle den Server starten/)).toBeTruthy();
  const add=screen.getByRole("button",{name:/new\.gguf zum Server hinzufügen/i});
  expect(add).toHaveProperty("disabled",false);
  expect(screen.queryByText(/noch keinem Profil zugeordnet/)).toBeNull();
  fireEvent.click(add);
  fireEvent.click(screen.getByRole("button",{name:"Modell zum Server hinzufügen"}));
  expect(await screen.findByText(/Es ist beim nächsten Serverstart verfügbar/)).toBeTruthy();
  await answerConfirmation("Bestätigen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("add_local_model",expect.objectContaining({modelFile:expect.stringMatching(/new\.gguf$/)})));
  expect(backend.invoke).not.toHaveBeenCalledWith("server_action",expect.anything());
 }); it("previews all models once and applies only after one confirmation",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));
  fireEvent.click(await screen.findByRole("button",{name:"Alle Modelle hinzufügen"}));
  await waitFor(()=>expect(document.querySelector(".confirm-modal[open]")).not.toBeNull());
  expect(within(document.querySelector(".confirm-modal[open]") as HTMLElement).getByText(/Modelltyp unbekannt/)).toBeTruthy();
  expect(backend.invoke).not.toHaveBeenCalledWith("add_bulk_models",expect.anything());
  await answerConfirmation("Modelle hinzufügen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("add_bulk_models",expect.objectContaining({serverRoot:"D:\\NMS-Fixture\\Server",modelRoot:"D:\\NMS-Fixture\\Models",expected:expect.objectContaining({configSha256:"abc"})})));
 });
 it("does not add models when the combined confirmation is cancelled",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));
  fireEvent.click(await screen.findByRole("button",{name:"Alle Modelle hinzufügen"}));await answerConfirmation("Abbrechen");
  expect(backend.invoke).not.toHaveBeenCalledWith("add_bulk_models",expect.anything());
 }); it("offers an unprofiled local model without claiming verification",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));
  expect(await screen.findByText(/new\.gguf/)).toBeTruthy();fireEvent.click(screen.getByRole("button",{name:/zum Server hinzufügen/i}));
  expect(screen.getByText(/nicht automatisch als getestet/)).toBeTruthy();
 });
});

it("saves last-model and idle settings without selecting a profile",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Einstellungen"}));
  const toggle=await screen.findByRole("checkbox",{name:"Beim Serverstart das zuletzt geladene Modell laden"});expect((toggle as HTMLInputElement).checked).toBe(true);
  expect(screen.queryByLabelText("Startmodell")).toBeNull();
  fireEvent.click(toggle);fireEvent.change(screen.getByLabelText("Modell bei Inaktivität entladen"),{target:{value:"15"}});
  expect(backend.invoke).not.toHaveBeenCalledWith("set_model_lifecycle",expect.anything());
  fireEvent.click(screen.getByRole("button",{name:"Modellbetrieb übernehmen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_model_lifecycle",{serverRoot:"D:\\NMS-Fixture\\Server",settings:{loadLastModel:false,idleMinutes:15}}));
});
it("shows a sleeping profile and allows waking or unloading it",async()=>{
 const data=initial();data.profiles[0].state="sleeping";backend.data=data;
 render(<App/>);await screen.findByRole("button",{name:"Übersicht"});
 expect((await screen.findAllByText(/Ruhezustand/)).length).toBeGreaterThan(0);
 expect(screen.getByRole("button",{name:"Laden"})).not.toHaveProperty("disabled",true);
 expect(screen.getByRole("button",{name:"Entladen"})).not.toHaveProperty("disabled",true);
});
it("shows the server button spinner while a start is pending",async()=>{
  backend.data.routerAvailable=false;
  const previous=backend.invoke.getMockImplementation()!;let finish:((value:string)=>void)|undefined;
  backend.invoke.mockImplementation((name:string,args:Record<string,string>)=>name==="server_action"?new Promise<string>(resolve=>{finish=resolve}):previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(await screen.findByRole("button",{name:"Server starten"}));
  const pending=await screen.findByRole("button",{name:"Server startet …"});expect(pending).toHaveProperty("disabled",true);expect(pending.querySelector(".button-spinner")).not.toBeNull();
  finish?.("Server gestartet");await waitFor(()=>expect(screen.queryByRole("button",{name:"Server startet …"})).toBeNull());
});

it.each([
  {label:"Server stoppen",question:"Server wirklich stoppen?",pending:"Server stoppt …",action:"stop",other:"Neustart"},
  {label:"Neustart",question:"Server wirklich neu starten?",pending:"Startet neu …",action:"restart",other:"Server stoppen"},
])("shows a spinner only on the active button for $action",async({label,question,pending,action,other})=>{
  const previous=backend.invoke.getMockImplementation()!;
  let finish:((value:string)=>void)|undefined;
  backend.invoke.mockImplementation((name:string,args:Record<string,string>)=>name==="server_action"?new Promise<string>(resolve=>{finish=resolve}):previous(name,args));
  render(<App/>);
  const control=await screen.findByRole("button",{name:label});
  await waitFor(()=>expect(control).toHaveProperty("disabled",false));
  fireEvent.click(control);
  expect(await screen.findByRole("dialog",{name:question})).toBeTruthy();
  await answerConfirmation("Abbrechen");
  expect(backend.invoke).not.toHaveBeenCalledWith("server_action",expect.anything());
  fireEvent.click(screen.getByRole("button",{name:label}));
  await answerConfirmation(label);
  const active=await screen.findByRole("button",{name:pending});
  const idle=screen.getByRole("button",{name:other});
  expect(active).toHaveProperty("disabled",true);
  expect(active.querySelector(".button-spinner")).not.toBeNull();
  expect(idle).toHaveProperty("disabled",true);
  expect(idle.querySelector(".button-spinner")).toBeNull();
  expect(backend.invoke).toHaveBeenCalledWith("server_action",expect.objectContaining({action}));
  finish?.("Aktion abgeschlossen");
  await waitFor(()=>expect(screen.queryByRole("button",{name:pending})).toBeNull());
});


it("identifies both llama.cpp builds in the server status",async()=>{
  backend.data.info={build:"b123 / b456",gpus:[
    {slot:1,device:"CUDA0",backend:"cuda",name:"NVIDIA GeForce",build:"b123"},
    {slot:2,device:"Vulkan1",backend:"vulkan",name:"AMD Radeon",build:"b456"},
  ]};
  render(<App/>);
  const status=within(await screen.findByRole("region",{name:"Serverstatus"}));
  expect(await status.findByText("Je GPU ein Modell")).toBeTruthy();
  expect(status.getByText("CUDA0 · llama.cpp b123").previousSibling?.textContent).toBe("NVIDIA GeForce");
  expect(status.getByText("Vulkan1 · llama.cpp b456").previousSibling?.textContent).toBe("AMD Radeon");
});

it("renews the certificate for the entered address after confirmation",async()=>{
  const original=backend.invoke.getMockImplementation()!;
  let renewed=false;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="renew_network_certificate") renewed=true;
    if(name==="certificate_fingerprint" && renewed) return "B".repeat(64);
    return original(name,args);
  });
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
  const ip=await screen.findByLabelText("Netzwerkadresse");
  fireEvent.change(ip,{target:{value:"10.42.0.21"}});
  const renew=screen.getByRole("button",{name:"Zertifikat erneuern"});
  fireEvent.click(renew);
  expect(await screen.findByText(/wird für 10\.42\.0\.21 erstellt/)).toBeTruthy();
  await answerConfirmation("Abbrechen");
  expect(backend.invoke).not.toHaveBeenCalledWith("renew_network_certificate",expect.anything());
  fireEvent.click(renew);
  await answerConfirmation("Erneuern");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("renew_network_certificate",expect.objectContaining({settings:expect.objectContaining({lanAddress:"10.42.0.21"})})));
  expect(await screen.findByText("B".repeat(64))).toBeTruthy();
});

it("shows the public certificate and exports only on click",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
  const button=await screen.findByRole("button",{name:"Zertifikat speichern"});await waitFor(()=>expect(button).not.toHaveProperty("disabled",true));
  expect(screen.getByText("A".repeat(64))).toBeTruthy();fireEvent.click(button);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("export_certificate",{serverRoot:"D:\\NMS-Fixture\\Server"}));
  fireEvent.click(screen.getByText("Wie richte ich HTTPS auf einem anderen Gerät ein?"));fireEvent.click(screen.getByRole("button",{name:"Zertifikat erklärt"}));
  const guide=await screen.findByTitle("Nemory Model Server Handbuch");expect(guide.getAttribute("sandbox")).toBe("allow-same-origin");expect(guide.getAttribute("srcdoc")).toContain("HTTPS und das Serverzertifikat");const doc=document.implementation.createHTMLDocument("Handbuch");
  doc.body.innerHTML='<span id="guide-app-version" hidden></span><nav><a href="#zertifikat">HTTPS</a></nav><article><section id="zertifikat">Zertifikat</section></article>';
  const scroll=vi.fn();
  doc.getElementById("zertifikat")!.scrollIntoView=scroll;
  Object.defineProperty(guide,"contentDocument",{value:doc});
  fireEvent.load(guide);
  expect(scroll).toHaveBeenCalledWith({block:"start"});
  expect(doc.querySelector('nav a[aria-current="location"]')?.getAttribute("href")).toBe("#zertifikat");
  await waitFor(()=>expect(doc.getElementById("guide-app-version")?.textContent).toBe("Version 0.1.6"));expect(backend.invoke).not.toHaveBeenCalledWith("open_readme");
});

it("opens the full offline guide inside the app",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(await screen.findByRole("button",{name:"Handbuch"}));
  const guide=await screen.findByTitle("Nemory Model Server Handbuch");
  expect(guide.getAttribute("sandbox")).toBe("allow-same-origin");
  expect(guide.getAttribute("srcdoc")).toContain("Modellkatalog und Downloads");
  expect(guide.getAttribute("srcdoc")).toContain("API und Zugang");
  expect(guide.getAttribute("srcdoc")).toContain("danach alle 24 Stunden");
  expect(backend.invoke).not.toHaveBeenCalledWith("open_readme");
});
it("hides a successful action notice after six seconds",async()=>{
  backend.data.routerAvailable=false;render(<App/>);
  const start = await screen.findByRole("button",{name:"Server starten"});
  await waitFor(()=>expect(start).toHaveProperty("disabled",false));
  fireEvent.click(start);
  expect(await screen.findByText("Aktion abgeschlossen")).toBeTruthy();
  await waitFor(()=>expect(screen.queryByText("Aktion abgeschlossen")).toBeNull(),{timeout:8000});
},10000);

it("keeps other active key buttons visually stable while creating a key",async()=>{
  const previous=backend.invoke.getMockImplementation()!;let finish:((value:string)=>void)|undefined;
  backend.invoke.mockImplementation((name:string,args:Record<string,string>)=>name==="change_api_key"&&args.action==="create"?new Promise<string>(resolve=>{finish=resolve}):previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
  const copy=await screen.findByRole("button",{name:"Kopieren"});fireEvent.change(screen.getByLabelText("Name des neuen Schlüssels"),{target:{value:"Test"}});fireEvent.click(screen.getByRole("button",{name:"Schlüssel erstellen"}));
  await waitFor(()=>expect(copy).toHaveProperty("disabled",true));expect(copy.className).toContain("busy-preserve");expect(screen.getByRole("button",{name:"Entfernen"}).className).toContain("busy-preserve");expect(screen.getByRole("button",{name:"Zugriff übernehmen"}).className).toContain("busy-preserve");
  finish?.("Erstellt");await waitFor(()=>expect(copy).toHaveProperty("disabled",false));
});

it("checks runtime updates automatically and on request and labels preview builds",async()=>{
 const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="check_runtime_update"?{currentBuild:12496,latestBuild:12532,isPrerelease:true,updateAvailable:true,cudaUpdateAvailable:false,cudaDigest:"a".repeat(64)}:previous(name,args));
 render(<App/>);fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));expect(await screen.findByText("Laufzeit-Update verfügbar")).toBeTruthy();expect(screen.getByText(/Vorabversion/)).toBeTruthy();expect(backend.invoke).toHaveBeenCalledWith("check_runtime_update",{serverRoot:"D:\\NMS-Fixture\\Server"});fireEvent.click(screen.getByRole("button",{name:"Auf Updates prüfen"}));await waitFor(()=>expect(backend.invoke.mock.calls.filter(call=>call[0]==="check_runtime_update")).toHaveLength(2));
});

it("asks again after reinstall even when old paths exist, then remembers the confirmed installation",async()=>{
  localStorage.setItem("serverRoot","D:\\NMS-Fixture\\Server");localStorage.setItem("modelRoot","D:\\NMS-Fixture\\Models");localStorage.setItem("nmsSetupInstallation","old-installation");
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="setup_options"?{installed:true,available:true,installationId:"new-installation",serverRoot:"E:\\New Server",modelRoot:"E:\\New Models"}:previous(name,args));
  render(<App/>);expect(await screen.findByRole("heading",{name:"Server einrichten"})).toBeTruthy();
  expect(backend.invoke).not.toHaveBeenCalledWith("reconcile_auto_models",expect.anything());
  expect((screen.getByLabelText("Serverordner") as HTMLInputElement).value).toBe("D:\\NMS-Fixture\\Server");
  expect((screen.getByLabelText("Modellordner") as HTMLInputElement).value).toBe("D:\\NMS-Fixture\\Models");
  fireEvent.click(screen.getByRole("button",{name:"Einrichtung übernehmen"}));
  await waitFor(()=>expect(localStorage.getItem("nmsSetupInstallation")).toBe("new-installation"));
  expect(backend.invoke).not.toHaveBeenCalledWith("setup_new_instance",expect.anything());
});

it("requires explicit setup before touching a development server on a fresh installed copy",async()=>{
  localStorage.clear();
  backend.updateListeners.clear();const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="setup_options")return {available:true,serverRoot:"E:\\NMS Data\\Server",modelRoot:"E:\\NMS Data\\Models"};
    if(name==="network_diagnostics")return {ips:["192.168.1.22"],rules:[]};
    if(name==="setup_new_instance")return "Server eingerichtet";
    return previous(name,args);
  });
  render(<App/>);expect(await screen.findByRole("heading",{name:"Server einrichten"})).toBeTruthy();
  expect(backend.invoke).not.toHaveBeenCalledWith("reconcile_auto_models",expect.anything());
  await waitFor(()=>expect((screen.getByLabelText("Private IPv4-Adresse dieses PCs") as HTMLInputElement).value).toBe("192.168.1.22"));
  fireEvent.click(screen.getByRole("button",{name:"Einrichtung übernehmen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("setup_new_instance",{serverRoot:"E:\\NMS Data\\Server",modelRoot:"E:\\NMS Data\\Models",lanAddress:"192.168.1.22"}));
  await waitFor(()=>expect(localStorage.getItem("serverRoot")).toBe("E:\\NMS Data\\Server"));
});

it("lets a fresh installed app explicitly use an existing server without provisioning or overwriting it",async()=>{
  localStorage.clear();
  backend.updateListeners.clear();const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="setup_options"?{installed:true,available:true,serverRoot:"E:\\New Server",modelRoot:"E:\\Models"}:previous(name,args));
  render(<App/>);fireEvent.click(await screen.findByRole("radio",{name:"Vorhandene Einrichtung verwenden"}));
  fireEvent.change(screen.getByLabelText("Serverordner"),{target:{value:"D:\\NMS-Fixture\\Server"}});fireEvent.change(screen.getByLabelText("Modellordner"),{target:{value:"D:\\NMS-Fixture\\Models"}});
  fireEvent.click(screen.getByRole("button",{name:"Einrichtung übernehmen"}));await waitFor(()=>expect(localStorage.getItem("serverRoot")).toBe("D:\\NMS-Fixture\\Server"));
  expect(backend.invoke).not.toHaveBeenCalledWith("setup_new_instance",expect.anything());
});

it("selects setup folders without saving them and leaves the path unchanged on cancellation",async()=>{
  localStorage.clear();
  backend.updateListeners.clear();const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="setup_options")return {installed:true,available:true,serverRoot:"E:\\Old Server",modelRoot:"E:\\Old Models"};
    if(name==="select_folder")return args.purpose==="server"?"D:\\Chosen Server":null;
    if(name==="setup_new_instance")return "Server eingerichtet";
    return previous(name,args);
  });
  render(<App/>);fireEvent.click(await screen.findByRole("button",{name:"Serverordner auswählen"}));
  await waitFor(()=>expect((screen.getByLabelText("Serverordner") as HTMLInputElement).value).toBe("D:\\Chosen Server"));
  fireEvent.click(screen.getByRole("button",{name:"Modellordner auswählen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("select_folder",{purpose:"model",initial:"E:\\Old Models"}));
  expect((screen.getByLabelText("Modellordner") as HTMLInputElement).value).toBe("E:\\Old Models");
  expect(backend.invoke).not.toHaveBeenCalledWith("setup_new_instance",expect.anything());
  fireEvent.click(screen.getByRole("button",{name:"Einrichtung übernehmen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("setup_new_instance",{serverRoot:"D:\\Chosen Server",modelRoot:"E:\\Old Models",lanAddress:"10.42.0.10"}));
});

it("fails closed when an installed server runtime is missing",async()=>{
  localStorage.clear();
  backend.updateListeners.clear();const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="setup_options"?{installed:true,available:false,serverRoot:"E:\\New Server",modelRoot:"E:\\Models"}:previous(name,args));
  render(<App/>);expect(await screen.findByRole("heading",{name:"Installation prüfen"})).toBeTruthy();
  expect(backend.invoke).not.toHaveBeenCalledWith("reconcile_auto_models",expect.anything());expect(localStorage.getItem("serverRoot")).toBeNull();
});

it("shows the conflicting program and blocks server start",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="server_snapshot"?{...structuredClone(backend.data),routerAvailable:false,profiles:[],portConflict:"Port 11113 ist durch anderes-programm.exe (PID 1234) belegt."}:previous(name,args));
  render(<App/>);expect(await screen.findByText(/Port 11113 ist durch anderes-programm/)).toBeTruthy();expect((screen.getByRole("button",{name:"Server starten"}) as HTMLButtonElement).disabled).toBe(true);
});

it.each([false,true])("shows NMS update progress and waits for restart confirmation (%s)",async(confirmed)=>{
 const fallback=backend.invoke.getMockImplementation()!;
 let channel: { onmessage: (event: AppUpdateProgress) => void };
 let finish: () => void;
 backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="check_app_update")return {currentVersion:"0.1.0",availableVersion:"0.1.1",state:"available",installReady:true,notes:"- Verbesserter Download\n- Zuverlässiger Neustart"};
   if(name==="install_app_update"){
     channel=args.onProgress as unknown as typeof channel;
     return new Promise<void>(resolve=>{finish=resolve});
   }
   if(name==="confirm_app_update_restart")return null;
   return fallback(name,args);
 });
 render(<App/>);
 fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
 fireEvent.click(await screen.findByText("App aktualisieren",{selector:"button"}));
 const dialog=await screen.findByRole("dialog",{name:"App aktualisieren"});
 expect(within(dialog).getByText(/Änderungen in Version 0\.1\.1/)).toBeTruthy();
 expect(within(dialog).getByText(/Verbesserter Download.*Zuverlässiger Neustart/)).toBeTruthy();
 expect(backend.invoke).not.toHaveBeenCalledWith("install_app_update",expect.anything());
 fireEvent.click(within(dialog).getByRole("button",{name:"Abbrechen"}));
 expect(backend.invoke).not.toHaveBeenCalledWith("install_app_update",expect.anything());
 fireEvent.click(screen.getByText("App aktualisieren",{selector:"button"}));
 fireEvent.click(within(await screen.findByRole("dialog",{name:"App aktualisieren"})).getByRole("button",{name:"Herunterladen"}));
 await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("install_app_update",{
   version:"0.1.1",language:"de",onProgress:expect.objectContaining({onmessage:expect.any(Function)}),
 }));
 act(()=>channel.onmessage({phase:"downloading",downloadedBytes:75,totalBytes:100}));
 expect(screen.getByRole("progressbar",{name:"App-Update wird heruntergeladen …"})).toHaveProperty("value",75);
 expect(screen.getByText("75 %")).toBeTruthy();
 act(()=>channel.onmessage({phase:"verifying"}));
 expect(screen.getByRole("progressbar",{name:"Signatur wird geprüft …"})).toBeTruthy();
 act(()=>channel.onmessage({phase:"awaitingRestart"}));
 const restart=await screen.findByRole("dialog",{name:"App neu starten?"});
 expect(backend.invoke).not.toHaveBeenCalledWith("confirm_app_update_restart",expect.anything());
 fireEvent.click(within(restart).getByRole("button",{name:confirmed?"Jetzt neu starten":"Abbrechen"}));
 await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("confirm_app_update_restart",{confirmed}));
 if(confirmed){
   act(()=>channel.onmessage({phase:"installing"}));
   expect(screen.getByRole("progressbar",{name:"Update wird installiert …"})).toBeTruthy();
 }
 await act(async()=>finish());
 expect(screen.queryByRole("progressbar")).toBeNull();
});

it("checks NMS updates at startup and on demand",async()=>{
 const fallback=backend.invoke.getMockImplementation()!;
 backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="check_app_update"?{currentVersion:"0.1.0",availableVersion:"0.1.1",state:"available"}:fallback(name,args));
 render(<App/>);await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("check_app_update"));fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));expect(await screen.findByText(/Version 0.1.1 ist verfügbar/)).toBeTruthy();
 fireEvent.click(screen.getByRole("button",{name:"Nach Updates suchen"}));await waitFor(()=>expect(backend.invoke.mock.calls.filter(call=>call[0]==="check_app_update")).toHaveLength(2));
});

it("can expand the installed version's release notes in settings",async()=>{
 const fallback=backend.invoke.getMockImplementation()!;
 backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="check_app_update"
   ? {currentVersion:"0.1.13",availableVersion:"0.1.13",state:"current",notes:"Ein kurzer Änderungsverlauf."}
   : fallback(name,args));
 render(<App/>);
 fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
 const summary=await screen.findByText("Änderungen in Version 0.1.13");
 const details=summary.closest("details")!;
 expect(details.open).toBe(false);
 fireEvent.click(summary);
 expect(details.open).toBe(true);
 expect(within(details).getByText("Ein kurzer Änderungsverlauf.")).toBeTruthy();
});


it("keeps a dismissed app-update overlay hidden for that version across launches", async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  let version="0.1.6";
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="check_app_update"
    ? {currentVersion:"0.1.5",availableVersion:version,state:"available",installReady:true} : fallback(name,args));
  const first=render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Für diese Version nicht mehr anzeigen"}));
  expect(JSON.parse(localStorage.getItem("nmsIgnoredUpdates")!)).toEqual(["app:0.1.6"]);
  first.unmount();
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  expect(await screen.findByText("Version 0.1.6 ist verfügbar.")).toBeTruthy();
  expect(screen.queryByRole("button",{name:"Für diese Version nicht mehr anzeigen"})).toBeNull();
  version="0.1.7";
  fireEvent.click(screen.getByRole("button",{name:"Nach Updates suchen"}));
  expect(await screen.findByText("Nemory Model Server 0.1.7 ist verfügbar.")).toBeTruthy();
  expect(screen.getByRole("button",{name:"Für diese Version nicht mehr anzeigen"})).toBeTruthy();
});

it.each(["llama","cuda"] as const)("shows both runtime states and installs the selected %s component after confirmation",async(component)=>{
  const fallback=backend.invoke.getMockImplementation()!;
  const status={currentBuild:12496,latestBuild:12541,updateAvailable:component==="llama",cudaUpdateAvailable:component==="cuda",cudaDigest:"a".repeat(64)};
  let onProgress: { onmessage: (event: RuntimeProgress) => void };
  let complete: (result: unknown) => void;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="check_runtime_update")return status;
    if(name==="install_runtime_update"){
      onProgress=args.onProgress as unknown as typeof onProgress;
      return new Promise(resolve=>{complete=resolve});
    }
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const check=await screen.findByRole("button",{name:"Auf Updates prüfen"});
  const table=screen.getByRole("table",{name:"Laufzeit-Updates"});
  await waitFor(()=>expect(check).toHaveProperty("disabled",false));
  const summary=await screen.findByText("Laufzeit-Update verfügbar");
  expect(summary.previousElementSibling?.tagName.toLowerCase()).toBe("svg");
  expect(within(table).getByText("Aktuell")).toBeTruthy();
  const action=within(table).getByRole("button",{name:(component==="llama"?"llama.cpp":"CUDA")+"-Update installieren"});
  fireEvent.click(action);
  await answerConfirmation("Abbrechen");
  expect(backend.invoke).not.toHaveBeenCalledWith("install_runtime_update",expect.anything());
  fireEvent.click(action);
  await answerConfirmation("Installieren");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("install_runtime_update",{
    serverRoot:"D:\\NMS-Fixture\\Server",component,expectedBuild:12541,expectedCudaDigest:status.cudaDigest,
    onProgress:expect.objectContaining({onmessage:expect.any(Function)}),
  }));
  const row=within(table).getByRole("rowheader",{name:component==="llama"?/llama\.cpp/:/CUDA/}).closest("tr")!;
  expect(within(row).getByText("Update wird vorbereitet …")).toBeTruthy();
  act(()=>onProgress.onmessage({phase:"downloading",component,downloadedBytes:30,totalBytes:100}));
  expect(within(row).getByRole("progressbar")).toHaveProperty("value",30);
  expect(within(row).getByText("30 %")).toBeTruthy();
  act(()=>onProgress.onmessage({phase:"preparing"}));
  expect(within(row).getByText("Paket wird geprüft und vorbereitet …")).toBeTruthy();
  act(()=>onProgress.onmessage({phase:"installing"}));
  expect(within(row).getByText("Laufzeit wird installiert …")).toBeTruthy();
  await act(async()=>complete({...status,updateAvailable:false,cudaUpdateAvailable:false}));
  await waitFor(()=>expect(within(table).getAllByText("Aktuell")).toHaveLength(2));
  expect(screen.queryByText("Laufzeit-Update verfügbar")).toBeNull();
});


it.each([false,true])("updates all runtimes in order, even when the last update fails (%s)",async(failVulkan)=>{
  const fallback=backend.invoke.getMockImplementation()!;
  const vulkan={runtimeMissing:false,currentBuild:13007,latestBuild:13042,updateAvailable:true,digest:"b".repeat(64),isPrerelease:true};
  const offer={currentBuild:13007,latestBuild:13041,updateAvailable:true,cudaUpdateAvailable:true,cudaDigest:"a".repeat(64),vulkan};
  let finishNvidia: ()=>void;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="check_runtime_update")return offer;
    if(name==="install_runtime_update")return new Promise(resolve=>{
      finishNvidia=()=>resolve({...offer,currentBuild:offer.latestBuild,updateAvailable:false,cudaUpdateAvailable:false,vulkan:null});
    });
    if(name==="install_vulkan_runtime"){
      if(failVulkan)throw new Error("Vulkan test failure");
      return {...vulkan,currentBuild:vulkan.latestBuild,updateAvailable:false};
    }
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const bulk=await screen.findByRole("button",{name:"Alle aktualisieren"});
  const check=screen.getByRole("button",{name:"Auf Updates prüfen"});
  expect(bulk.previousElementSibling).toBe(check);
  await waitFor(()=>expect(bulk).toHaveProperty("disabled",false));
  const table=screen.getByRole("table",{name:"Laufzeit-Updates"});
  for(const [name,version] of [["llama.cpp","b13041"],["CUDA","12.4"],["AMD (Vulkan)","b13042"]]){
    const action=within(table).getByRole("button",{name:name+"-Update installieren"});
    expect(within(action).getByText(version)).toBeTruthy();
  }
  fireEvent.click(bulk);
  await answerConfirmation("Abbrechen");
  expect(backend.invoke).not.toHaveBeenCalledWith("install_runtime_update",expect.anything());
  expect(backend.invoke).not.toHaveBeenCalledWith("install_vulkan_runtime",expect.anything());
  fireEvent.click(bulk);
  await answerConfirmation("Installieren");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("install_runtime_update",expect.objectContaining({
    component:"llama",expectedBuild:offer.latestBuild,expectedCudaDigest:offer.cudaDigest
  })));
  expect(bulk).toHaveProperty("disabled",true);
  expect(backend.invoke).not.toHaveBeenCalledWith("install_vulkan_runtime",expect.anything());
  await act(async()=>finishNvidia());
  expect(backend.invoke).toHaveBeenCalledWith("install_vulkan_runtime",expect.objectContaining({
    expectedBuild:vulkan.latestBuild,expectedDigest:vulkan.digest
  }));
  expect(backend.invoke.mock.calls.filter(([name])=>name==="install_runtime_update")).toHaveLength(1);
  expect(within(table).getAllByText("Aktuell")).toHaveLength(failVulkan?2:3);
  expect(bulk).toHaveProperty("disabled",!failVulkan);
});

it("keeps the runtime check button unchanged while an app update check is in progress",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  let finish: ((result:unknown)=>void) | undefined;
  let appChecks=0;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="check_app_update"){
      if(appChecks++===0)return {currentVersion:"0.1.6",availableVersion:"0.1.6",state:"current"};
      return new Promise(resolve=>{finish=resolve});
    }
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const current=await screen.findByText("Die installierte Version ist aktuell.");
  expect(current.closest("[role=status]")?.className).toContain("update-current");
  expect(current.closest("[role=status]")?.querySelector("svg")).toBeTruthy();
  const runtime=await screen.findByRole("button",{name:"Auf Updates prüfen"});
  const oldClass=runtime.className;
  fireEvent.click(screen.getByRole("button",{name:"Nach Updates suchen"}));
  await waitFor(()=>expect(finish).toBeDefined());
  expect(runtime).toHaveProperty("disabled",false);
  expect(runtime.className).toBe(oldClass);
  expect(runtime.textContent).toBe("Auf Updates prüfen");
  finish?.({currentVersion:"0.1.6",availableVersion:"0.1.7",state:"available"});
  const available=await screen.findByText("Version 0.1.7 ist verfügbar.");
  expect(available.closest("[role=status]")?.className).toContain("update-warning");
  expect(available.closest("[role=status]")?.querySelector("svg")).toBeTruthy();
});

it("offers a runtime retry if the automatic check fails",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  let checks=0;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="check_runtime_update"&&checks++===0)throw "GitHub ist nicht erreichbar.";
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  expect(await screen.findAllByText("Status nicht verfügbar")).toHaveLength(3);
  fireEvent.click(await screen.findByRole("button",{name:"Auf Updates prüfen"}));
  await waitFor(()=>expect(screen.getAllByText("Aktuell")).toHaveLength(2));
});

it("keeps Strata in the runtime table and rereads its local status using the shared check",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  let version:string|null=null;
  backend.invoke.mockImplementation(async(name,args)=>{
    if (name==="get_strata_runtime_status") return {...await fallback(name,args),controlFound:version!==null,controlVersion:version};
    if (name==="check_strata_update") return null;
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const table=within(screen.getByRole("table",{name:"Laufzeit-Updates"}));
  expect(await table.findByText("Strata Control fehlt")).toBeTruthy();
  version="v0.2.29";
  fireEvent.click(await screen.findByRole("button",{name:"Auf Updates prüfen"}));
  expect(await table.findByText("Strata Control gefunden")).toBeTruthy();
  expect(table.getByText(version)).toBeTruthy();
  expect(table.queryByText("Strata-Details")).toBeNull();
  expect(table.queryByRole("button",{name:/Strata.*installieren/i})).toBeNull();
});

it.each(["0.1.78","0.1.85"])("updates Strata Control %s with the other runtimes",async controlVersion=>{
  const fallback=backend.invoke.getMockImplementation()!;
  let installed={controlVersion:"0.1.78",engineVersion:"0.1.73",qwen4Version:"0.1.77",glimmerVersion:"0.1.75",sequence:154};
  const current={...installed,installed:true,updateAvailable:false};
  const update={...current,controlVersion,qwen4Version:"0.1.78",updateAvailable:true,sequence:155};
  let offer=current;
  backend.invoke.mockImplementation(async(name,args)=>{
    if(name==="get_strata_runtime_status") return {controlFound:true,runtimeReady:true,controlVersion:installed.controlVersion,managed:installed};
    if(name==="check_strata_update")return offer;
    if(name==="install_strata_update"){
      installed=update;
      return {...update,updateAvailable:false};
    }
    return fallback(name,args);
  });
  render(<App/>);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("check_strata_update",{serverRoot:"D:\\NMS-Fixture\\Server"}));
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const row=within(await screen.findByRole("row",{name:/^Strata/}));
  expect(await row.findByText("Aktuell")).toBeTruthy();
  const versions=within(row.getByLabelText("Strata-Komponenten"));
  const component=(label:string)=>within(versions.getByText(label).parentElement!);
  expect(component("Strata Control").getByText("0.1.78")).toBeTruthy();
  expect(component("Allgemeine Engine").getByText("0.1.73")).toBeTruthy();
  expect(component("Qwen4").getByText("0.1.77")).toBeTruthy();
  expect(component("Muse Glimmer").getByText("0.1.75")).toBeTruthy();
  expect(await row.findByText("Paketstand 154")).toBeTruthy();
  offer=update;
  await act(async()=>{for(const receive of [...backend.updateListeners])receive();});
  expect(await component("Qwen4").findByTitle("Update auf 0.1.78")).toBeTruthy();
  expect(component("Qwen4").getByText("0.1.77")).toBeTruthy();
  expect(component("Allgemeine Engine").queryByTitle(/Update auf/)).toBeNull();
  expect(component("Muse Glimmer").queryByTitle(/Update auf/)).toBeNull();
  if(controlVersion==="0.1.85") expect(component("Strata Control").getByTitle("Update auf 0.1.85")).toBeTruthy();
  expect(await screen.findByText("Ein Update für Strata ist verfügbar.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Alle aktualisieren"}));
  await answerConfirmation("Installieren");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("install_strata_update",expect.objectContaining({expectedSequence:155})));
  expect(await row.findByText("Aktuell")).toBeTruthy();
  expect(component("Strata Control").getByText(controlVersion)).toBeTruthy();
  expect(component("Qwen4").getByText("0.1.78")).toBeTruthy();
  expect(component("Qwen4").queryByTitle(/Update auf/)).toBeNull();
  expect(await row.findByText("Paketstand 155")).toBeTruthy();
});

it("shows a failed Strata feed check for an installed runtime and retries it manually",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  let checks=0;
  backend.invoke.mockImplementation(async(name,args)=>{
    if(name==="get_strata_runtime_status")return {runtimeReady:true,controlFound:true,controlVersion:"0.1.78",
      managed:{controlVersion:"0.1.78", engineVersion:"0.1.73", qwen4Version:"0.1.77", sequence:154}};
    if(name==="check_strata_update"){
      if(++checks===1)throw "Die Strata-Release-Quelle ist nicht erreichbar.";
      return {installed:true,updateAvailable:false,controlVersion:"0.1.78",engineVersion:"0.1.73",qwen4Version:"0.1.77",sequence:154};
    }
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const row=within(await screen.findByRole("row",{name:/^Strata/}));
  expect(await row.findByText("Status nicht verfügbar")).toBeTruthy();
  expect(await row.findByText("0.1.73")).toBeTruthy();
  expect(row.getByText("Paketstand 154")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Auf Updates prüfen"}));
  expect(await row.findByText("Aktuell")).toBeTruthy();
  expect(row.getByText("Nicht angeboten")).toBeTruthy();
});

it.each([false,true])("offers a signed Strata install or repair only after confirmation (repair=%s)",async(repairRequired)=>{
  const fallback=backend.invoke.getMockImplementation()!;
  const release={sequence:149,controlVersion:"0.1.75.2",engineVersion:"0.1.73",qwen4Version:"0.1.75.1",updateAvailable:true,installed:repairRequired,repairRequired};
  backend.invoke.mockImplementation(async(name,args)=>{
    if(name==="check_strata_update")return release;
    if(name==="install_strata_update")return {...release,updateAvailable:false,installed:true,repairRequired:false};
    return fallback(name,args);
  });
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  const table=within(screen.getByRole("table",{name:"Laufzeit-Updates"}));
  fireEvent.click(await table.findByRole("button",{name:repairRequired?"Strata reparieren":"Strata installieren"}));
  expect(backend.invoke).not.toHaveBeenCalledWith("install_strata_update",expect.anything());
  await answerConfirmation("Installieren");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("install_strata_update",
    expect.objectContaining({expectedSequence:149,serverRoot:"D:\\NMS-Fixture\\Server"})));
});

it("searches tagged Strata repositories without sending the GGUF model type filter",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  const repo="publisher/native-strata";
  backend.invoke.mockImplementation(async(name,args)=>name==="search_strata_catalogue" ?
    {models:[{id:repo}],nextCursor:null}:fallback(name,args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Modellkatalog"}));
  fireEvent.change(screen.getByLabelText("Modellformat"),{target:{value:"strata"}});
  fireEvent.change(screen.getByPlaceholderText("Modelle suchen, z. B. Qwen"),{target:{value:"native"}});
  fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  expect(await screen.findByRole("button",{name:new RegExp(repo)})).toBeTruthy();
  expect(backend.invoke).toHaveBeenCalledWith("search_strata_catalogue",{query:"native",author:null,sort:"downloads",cursor:null});
});

it("offers a first runtime installation in the dashboard and changes to server controls after installation",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  const offer={runtimeMissing:true,currentBuild:null,latestBuild:12541,updateAvailable:true,cudaUpdateAvailable:true,cudaDigest:"a".repeat(64)};
  let installed=false;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
    if(name==="server_snapshot")return {...initial(),runtimeMissing:!installed,routerAvailable:false,profiles:[]};
    if(name==="check_runtime_update")return offer;
    if(name==="install_runtime_update"){
      installed=true;
      return {...offer,runtimeMissing:false,currentBuild:12541,updateAvailable:false,cudaUpdateAvailable:false};
    }
    return fallback(name,args);
  });
  render(<App/>);
  const start=await screen.findByRole("button",{name:"Laufzeit installieren"});
  expect(screen.getByText("Laufzeit fehlt")).toBeTruthy();
  await waitFor(()=>expect(start).toHaveProperty("disabled",false));
  fireEvent.click(start);
  const confirmation=await screen.findByRole("dialog",{name:"Laufzeit installieren"});
  expect(within(confirmation).getByText("llama.cpp und die passende CUDA-Laufzeit herunterladen und installieren?")).toBeTruthy();
  fireEvent.click(within(confirmation).getByRole("button",{name:"Installieren"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("install_runtime_update",expect.objectContaining({component:"llama",expectedBuild:12541,expectedCudaDigest:offer.cudaDigest})));
  expect(await screen.findByText("Geprüfte Laufzeiten aktuell")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Übersicht"}));
  expect(screen.getByRole("button",{name:"Server starten"})).toBeTruthy();
});


it("checks both update sources again when the 24-hour event arrives",async()=>{
  render(<App/>);
  await screen.findByRole("button",{name:"Einstellungen"});
  await waitFor(()=>{
    expect(backend.invoke.mock.calls.filter(call=>call[0]==="check_app_update")).toHaveLength(1);
    expect(backend.invoke.mock.calls.filter(call=>call[0]==="check_runtime_update")).toHaveLength(1);
  });
  await act(async()=>{for(const callback of [...backend.updateListeners])callback()});
  await waitFor(()=>{
    expect(backend.invoke.mock.calls.filter(call=>call[0]==="check_app_update")).toHaveLength(2);
    expect(backend.invoke.mock.calls.filter(call=>call[0]==="check_runtime_update")).toHaveLength(2);
  });
  expect(backend.invoke).not.toHaveBeenCalledWith("install_app_update",expect.anything());
  expect(backend.invoke).not.toHaveBeenCalledWith("install_runtime_update",expect.anything());
});

it("stores independent runtime dismissals and announces the next build or CUDA package",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  let latestBuild=12541;
  let cudaDigest="a".repeat(64);
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="check_runtime_update"
    ? {currentBuild:12496,latestBuild,updateAvailable:true,cudaUpdateAvailable:true,cudaDigest}
    : fallback(name,args));
  const first=render(<App/>);
  const llama="llama.cpp b12541 ist verfügbar.";
  const cuda="Ein Update für CUDA 12.4 ist verfügbar.";
  const ignore=async(message:string)=>{
    const toast=(await screen.findByText(message)).closest(".status-toast") as HTMLElement;
    fireEvent.click(within(toast).getByRole("button",{name:"Für diese Version nicht mehr anzeigen"}));
  };
  await ignore(llama);
  expect(screen.queryByText(llama)).toBeNull();
  expect(screen.getByText(cuda)).toBeTruthy();
  await ignore(cuda);
  expect(JSON.parse(localStorage.getItem("nmsIgnoredUpdates")!)).toEqual(["llama:b12541","cuda:"+"a".repeat(64)]);
  first.unmount();

  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  await screen.findByRole("button",{name:"CUDA-Update installieren"});
  expect(screen.queryByText(llama)).toBeNull();
  expect(screen.queryByText(cuda)).toBeNull();
  latestBuild=12542;
  await act(async()=>{for(const callback of [...backend.updateListeners])callback()});
  expect(await screen.findByText("llama.cpp b12542 ist verfügbar.")).toBeTruthy();
  expect(screen.queryByText(cuda)).toBeNull();
  cudaDigest="b".repeat(64);
  await act(async()=>{for(const callback of [...backend.updateListeners])callback()});
  expect(await screen.findByText(cuda)).toBeTruthy();
});

it("reminds about a temporarily closed update again on the next daily check",async()=>{
  const fallback=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="check_app_update"
    ? {currentVersion:"0.1.5",availableVersion:"0.1.6",state:"available"} : fallback(name,args));
  render(<App/>);
  const message="Nemory Model Server 0.1.6 ist verfügbar.";
  const toast=(await screen.findByText(message)).closest(".status-toast") as HTMLElement;
  fireEvent.click(within(toast).getByRole("button",{name:"Hinweis schließen"}));
  await waitFor(()=>expect(screen.queryByText(message)).toBeNull());
  await act(async()=>{for(const callback of [...backend.updateListeners])callback()});
  expect(await screen.findByText(message)).toBeTruthy();
  expect(localStorage.getItem("nmsIgnoredUpdates")).toBeNull();
});

it("keeps previously ignored app versions hidden when migrating the stored preference",async()=>{
  localStorage.setItem("nmsIgnoredUpdateVersion","0.1.6");
  const fallback=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="check_app_update"
    ? {currentVersion:"0.1.5",availableVersion:"0.1.6",state:"available"} : fallback(name,args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));
  expect(await screen.findByText("Version 0.1.6 ist verfügbar.")).toBeTruthy();
  expect(screen.queryByText("Nemory Model Server 0.1.6 ist verfügbar.")).toBeNull();
});


it.each([true, false])("shows English release notes or falls back to legacy notes (%s)", async (translated) => {
  localStorage.setItem("nmsAppLanguage", "en");
  const fallback = backend.invoke.getMockImplementation()!;
  let available = false;
  const notes = translated
    ? { notes: "Handbuch aktualisiert", notesEn: "Manual updated" }
    : { notes: "Handbuch aktualisiert" };
  const expected = translated ? "Manual updated" : "Handbuch aktualisiert";
  backend.invoke.mockImplementation(async (name: string, args: Record<string, string>) => name === "check_app_update"
    ? { currentVersion: "0.1.17", availableVersion: available ? "0.1.18" : "0.1.17",
        state: available ? "available" : "current", installReady: true, ...notes }
    : fallback(name, args));
  render(<App/>);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  const summary = await screen.findByText("Changes in version 0.1.17");
  fireEvent.click(summary);
  expect(within(summary.closest("details")!).getByText(expected)).toBeTruthy();
  available = true;
  fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));
  const settings = screen.getByRole("region", { name: "Nemory Model Server updates" });
  fireEvent.click(await within(settings).findByRole("button", { name: "Update app" }));
  const dialog = await screen.findByRole("dialog", { name: "Update app" });
  expect(within(dialog).getByRole("button", { name: "Download" })).toBeTruthy();
  expect(within(dialog).getByText(new RegExp(expected))).toBeTruthy();
  if (translated) expect(within(dialog).queryByText(/Handbuch aktualisiert/)).toBeNull();
});

describe("language and sidebar status", () => {
  it("changes menu, settings, sidebar and manual to English and remembers the choice", async () => {
    const view = render(<App/>);
    const sidebar = await screen.findByRole("complementary");
    expect(within(sidebar).getByText("Dashboard")).toBeTruthy();
    await within(sidebar).findByText("Läuft");
    fireEvent.click(within(sidebar).getByRole("button", {name:"Einstellungen"}));
    fireEvent.change(screen.getByRole("combobox", {name:"Sprache"}), {target:{value:"en"}});

    expect(document.documentElement.lang).toBe("en");
    expect(within(sidebar).getByText("Local server")).toBeTruthy();
    expect(within(sidebar).getByRole("status").textContent).toBe("Running");
    expect(screen.getByRole("heading", {name:"Settings"})).toBeTruthy();
    fireEvent.click(within(sidebar).getByRole("button", {name:"Manual"}));
    expect(screen.getByTitle("Nemory Model Server Manual").getAttribute("srcdoc")).toContain("Settings for each model profile");
    expect(screen.getByTitle("Nemory Model Server Manual").getAttribute("srcdoc")).toContain("Updating the app and runtimes");
    expect(screen.getByTitle("Nemory Model Server Manual").getAttribute("srcdoc")).toContain("Import the certificate and API key directly in Nemory");

    view.unmount();
    render(<App/>);
    fireEvent.click(await screen.findByRole("button", {name:"Settings"}));
    const selector = screen.getByRole<HTMLSelectElement>("combobox", {name:"Language"});
    expect(selector.value).toBe("en");
    fireEvent.change(selector, {target:{value:"de"}});
    expect(document.documentElement.lang).toBe("de");
    fireEvent.click(screen.getByRole("button", {name:"Handbuch"}));
    expect(screen.getByTitle("Nemory Model Server Handbuch").getAttribute("srcdoc")).toContain("Modelleinstellungen pro Profil");
    expect(screen.getByTitle("Nemory Model Server Handbuch").getAttribute("srcdoc")).toContain("App und Laufzeiten aktualisieren");
    expect(screen.getByTitle("Nemory Model Server Handbuch").getAttribute("srcdoc")).toContain("Zertifikat und API-Schlüssel direkt in Nemory importieren");
  });

  it.each([
    ["running", true, undefined, "Läuft", "online"],
    ["stopped", false, undefined, "Gestoppt", "offline"],
    ["port conflict", false, "Port 11112 is in use.", "Port belegt", "warning"],
  ] as const)("shows the actual %s state and its dot", async (_scenario, routerAvailable, portConflict, status, tone) => {
    backend.data = {...backend.data, routerAvailable, portConflict};
    render(<App/>);
    const sidebar = await screen.findByRole("complementary");
    await within(sidebar).findByText(status);
    const statusLine = within(sidebar).getByRole("status");
    expect(statusLine.classList.contains(tone)).toBe(true);
    const lamp = within(statusLine).getByRole("img",{name:"Keine Modellaktivität"});
    expect(lamp.previousElementSibling?.classList.contains("side-dot")).toBe(true);
    expect(lamp.classList.contains("working")).toBe(false);
  });

  it("lights the sidebar lamp for live requests on other pages and turns it off again", async () => {
    const snapshot = initial();
    const profiles = snapshot.profiles.map(profile => ({...profile, slotBusy:false}));
    backend.data = {...snapshot, profiles, info:{capabilities:{schemaVersion:1}}, liveModelActivity:true};
    const {container} = render(<App/>);
    const sidebar = await screen.findByRole("complementary");
    expect(await screen.findByText("Aktiv",{selector:".activity-indicator small"})).toBeTruthy();
    expect(container.querySelector(".activity-orb.active i")).toBeTruthy();
    fireEvent.click(within(sidebar).getByRole("button",{name:"Downloads"}));
    const active = await within(sidebar).findByRole("img",{name:"Modell arbeitet"});
    expect(active.classList.contains("working")).toBe(true);
    expect(within(sidebar).getByRole("status").textContent).toBe("Läuft");
    backend.data.liveModelActivity = false;
    const idle = await within(sidebar).findByRole("img",{name:"Keine Modellaktivität"},{timeout:2000});
    expect(idle.classList.contains("working")).toBe(false);
    fireEvent.click(within(sidebar).getByRole("button",{name:"Übersicht"}));
    expect(screen.getByText("Bereit",{selector:".activity-indicator small"})).toBeTruthy();
    expect(container.querySelector(".activity-orb.active")).toBeNull();
  });

  it("alternates the rate and request usage in the same subtitle and keeps completed requests in the log", async () => {
    const snapshot = initial();
    backend.data = {...snapshot, info:{gpuMode:"separate",capabilities:{schemaVersion:1}}, liveModelActivity:true,
      liveTokenRates:[{gpuSlot:2,tokensPerSecond:24.5,inputTokens:121,outputTokens:24}]};
    const fallback = backend.invoke.getMockImplementation()!;
    backend.invoke.mockImplementation(async (name:string, args:Record<string,string>) => name === "api_activity" ? [{
      state:"finished",endpoint:"/v1/chat/completions",time:"2026-12-07T04:30:00.000Z",durationMs:500,
      status:200,protocol:"HTTPS",gpuSlot:2,inputTokens:121,outputTokens:57,
    }] : fallback(name,args));
    const {container} = render(<App/>);
    const status = await screen.findByText("24,5 Tok/s",{selector:".activity-status-line"});
    expect(container.querySelector(".overview-actions")?.textContent).not.toContain("Letzte Anfrage");
    expect(container.querySelector(".gpu-dashboard-stack .quick")).toBeNull();
    expect(await screen.findByText("Eingabe 121 · Ausgabe 24",{selector:".activity-status-line"},{timeout:3200})).toBe(status);
    backend.data.liveModelPhase = "unloading";
    expect(await screen.findByText("Modell wird entladen",{selector:".activity-status-line"})).toBe(status);
    backend.data.liveModelPhase = "loading";
    expect(await screen.findByText("Modell wird geladen",{selector:".activity-status-line"})).toBe(status);
    backend.data.liveModelPhase = undefined;
    backend.data.liveModelActivity = false;
    await waitFor(() => expect(status.textContent).toBe("Status unbekannt"));
    fireEvent.click(screen.getByRole("button", {name: "Monitoring"}));
    fireEvent.click(screen.getByRole("button",{name:"Anfragen & Logs"}));
    expect(await screen.findByText(/121 Eingabe-Token · 57 Ausgabe-Token/)).toBeTruthy();
  });

  it("shows shared allocations once and separates the SSD and prompt cache from RAM", async () => {
    const snapshot=initial();
    const group=(weightsMiB:number,contextMiB=0)=>({weightsMiB,contextMiB,computeMiB:0});
    backend.data={...snapshot,profiles:[{...snapshot.profiles[0],promptCacheOnDisk:true,loadedMemory:{
      gpus:[{gpuSlot:1,...group(8192)},{gpuSlot:2,...group(4096,1024)}],host:group(3072),
      mapped:true,solidState:true,lazyFileMiB:1024,mappedMiB:2048,promptCacheLimitMiB:8192,
    }},snapshot.profiles[1]]};
    const fallback=backend.invoke.getMockImplementation()!;
    backend.invoke.mockImplementation(async (name:string, args:Record<string,string>) =>
      name==="prompt_cache_action" ? {limitMiB:5120,profiles:[{id:snapshot.profiles[0].id,bytes:1024**3}]} : fallback(name,args));
    const {container}=render(<App/>);
    fireEvent.click(await screen.findByRole("button",{name:"Monitoring"}));
    const memory=await screen.findByRole("region",{name:"Modellspeicher"});
    expect(await within(memory).findByText("16,0 GiB zugewiesen")).toBeTruthy();
    expect(within(memory).getByText("GPU 1 · 8,0 GiB")).toBeTruthy();
    expect(within(memory).getByText("GPU 2 · 5,0 GiB")).toBeTruthy();
    expect(within(memory).getByText("PC-RAM · 3,0 GiB")).toBeTruthy();
    expect(within(memory).getByText("SSD · 1,0 GiB bei Bedarf")).toBeTruthy();
    const details=container.querySelector(".overview-memory details") as HTMLDetailsElement;
    details.open=true;
    fireEvent(details,new Event("toggle"));
    await waitFor(()=>expect(within(memory).getAllByText("1,0 GiB")).toHaveLength(2));
  });
});
