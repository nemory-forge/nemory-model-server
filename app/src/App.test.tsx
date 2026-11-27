import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import type { AppUpdateProgress, RuntimeProgress } from "./UpdateSettings";

const backend = vi.hoisted(() => ({ invoke: vi.fn(), data: {} as Record<string, unknown>, updateListeners: new Set<() => void>() }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: backend.invoke,
  Channel: class {
    constructor(public onmessage: (event: AppUpdateProgress | RuntimeProgress) => void) {}
  },
}));
vi.mock("@tauri-apps/api/app", () => ({ getVersion: async () => "0.1.6" }));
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
  localStorage.setItem("serverRoot","D:\\AI\\Server");localStorage.setItem("modelRoot","D:\\AI\\Models");
  backend.data=initial(); backend.invoke.mockReset();
  backend.invoke.mockImplementation(async (name:string, args:Record<string,string>) => {
    if(name==="check_runtime_update") return {currentBuild:12496,latestBuild:12496,updateAvailable:false,cudaUpdateAvailable:false,cudaDigest:"a".repeat(64)};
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
    if(name==="api_activity") return [];
    if(name==="gpu_activity") return {gpuPercent:12,vramUsedMiB:8192,vramTotalMiB:16384};
    if(name==="get_launch_context") return {serverRoot:"D:\\AI\\Server",autostart:false};
    if(name==="record_install_locations"||name==="set_tray_root"||name==="save_hf_token"||name==="remove_hf_token"||name==="open_readme") return null;
    if(name==="get_hf_token"||name==="take_tray_error"||name==="take_tray_stop") return null;
    if(name==="get_startup_preferences") return {appStart:false,serverStart:false,taskRegistered:false};
    if(name==="set_startup_preferences") return {...(args.preferences as unknown as Record<string,boolean>),taskRegistered:true};
    if(name==="model_storage") return {available:10737418240,total:107374182400};
    if(name==="prepare_model_removal") return {modelPath:"D:/model.gguf",profiles:["qwen3.8-27b-8k","qwen3.8-27b-16k"],files:["D:/model.gguf"]};
    if(name==="remove_model") return "Modell und zugehörige Profile entfernt.";
    if(name==="download_status") return null;
    if(name==="package_status") return null;
    if(name==="scan_model_files") return [{path:"D:\\AI\\Models\\new.gguf",size:400}];
    if(name==="preview_bulk_models") return {configSha256:"abc",plan:{add:[{path:"D:\\AI\\Models\\new.gguf",id:"new-8k",typeUnknown:true}],skipped:[{path:"D:\\AI\\Models\\other.gguf",reason:"Bereits als Profil vorhanden."}]}};
    if(name==="add_bulk_models") return "1 Modelle hinzugefügt";
    if(name==="search_huggingface") return {models:[{id:"publisher/example-GGUF",downloads:123}],nextCursor:null};
    if(name==="hub_details") return {id:"publisher/example-GGUF",revision:"a".repeat(40),gated:false,pipeline:"text-generation",card:{license:"apache-2.0"},tags:[],gguf:{architecture:"qwen",total:14000000000,context_length:32768},readme:"Test model card",files:[{path:"model-Q4_K_M.gguf",size:1024,sha256:"a".repeat(64)}],limitReached:false};
    if(name==="start_download") return "Download gestartet";
    if(name==="start_package_download") return "Paket gestartet";
    if(name==="create_local_profile"||name==="add_local_model") return "Modell hinzugefügt";
    if(name==="reconcile_auto_models") return [];
    if(name==="get_network_settings") return {localEnabled:true,lanEnabled:true,lanAddress:"192.168.178.10",httpPort:11111,httpsPort:11112,internalPort:11113};
    if(name==="set_network_settings") return "Netzwerkeinstellungen übernommen";
    if(name==="ensure_firewall_rules") return "Firewallregeln für das private Netzwerk wurden eingerichtet.";
    if(name==="network_diagnostics") return {ips:["192.168.178.10"],rules:[{name:"test",enabled:true,direction:"Inbound",action:"Allow",profile:"Private",port:"11112",remote:["192.168.178.130"]}]};
    if(name==="access_action") {if(args.action==="enable") backend.data.apiKeyEnabled=true; if(args.action==="disable") backend.data.apiKeyEnabled=false; return "Aktion abgeschlossen";}
    if(name==="server_action") {backend.data.http=args.action==="start";backend.data.https=args.action==="start";backend.data.routerAvailable=args.action==="start";return "Aktion abgeschlossen";}
    if(name==="model_action") return "Aktion abgeschlossen";
    if(name==="get_profile_settings") return {context:8192,gpuLayers:"99",temperature:null,maxTokens:null,reasoning:null,flashAttention:null,projector:null};
    if(name==="set_profile_settings") return "Modelleinstellungen gespeichert";
    throw Error(`Unexpected command: ${name}`);
  });
});
afterEach(() => {cleanup();vi.restoreAllMocks();});
const answerConfirmation=async(label:string)=>{await waitFor(()=>expect(document.querySelector(".confirm-modal[open]")).not.toBeNull());const dialog=document.querySelector(".confirm-modal[open]") as HTMLElement;fireEvent.click(within(dialog).getByRole("button",{name:label}));};

describe("API & Zugang", () => {
  it("controls key mode and does not disclose the key", async () => {
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
    const enable=await screen.findByRole("button",{name:"Schlüssel aktivieren"});await waitFor(()=>expect(enable).not.toHaveProperty("disabled",true));
    fireEvent.click(enable);await answerConfirmation("Aktivieren"); await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("access_action",{serverRoot:"D:\\AI\\Server",action:"enable"}));
    const disable=await screen.findByRole("button",{name:"Schlüssel deaktivieren"});
    fireEvent.click(screen.getByRole("button",{name:"Kopieren"}));await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("change_api_key",{serverRoot:"D:\\AI\\Server",action:"copy",keyId:"id1",name:null}));
    await waitFor(()=>expect(disable).not.toHaveProperty("disabled",true)); fireEvent.click(disable);await answerConfirmation("Deaktivieren");
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("access_action",{serverRoot:"D:\\AI\\Server",action:"disable"}));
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
    await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("ensure_firewall_rules",{serverRoot:"D:\\AI\\Server"}));
    expect(backend.invoke).not.toHaveBeenCalledWith("set_network_settings",expect.anything());
    expect(await screen.findByText("Firewallregeln für das private Netzwerk wurden eingerichtet.")).toBeTruthy();
  });
  it("displays firewall diagnostics without claiming external reachability", async () => {
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
    fireEvent.click(screen.getByRole("button",{name:/Netzwerk & Firewall prüfen/}));
    expect(await screen.findByText(/192\.168\.178\.130/)).toBeTruthy();expect(screen.getByText(/Zugriff von außen separat testen/)).toBeTruthy();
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
  it("uses the same confirmation for a stop requested from the notification area",async()=>{
    const previous=backend.invoke.getMockImplementation()!;let requested=true;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{if(name==="take_tray_stop"){const result=requested;requested=false;return result}return previous(name,args)});
    render(<App/>);await screen.findByRole("button",{name:"Übersicht"});expect(await screen.findByRole("dialog",{name:"Server wirklich stoppen?"})).toBeTruthy();await answerConfirmation("Abbrechen");expect(backend.invoke).not.toHaveBeenCalledWith("server_action",expect.objectContaining({action:"stop"}));
  });
});
describe("Aktivität",()=>{
 it("shows GPU use and filtered request status without showing chat contents",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="api_activity"?[{time:"2026-11-18T12:00:00.000Z",endpoint:"/v1/chat/completions",state:"finished",protocol:"HTTPS",status:200,durationMs:1500}]:name==="server_activity"?["Modellbearbeitung beendet"]:previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Aktivität"}));
  expect(await screen.findByText(/12 % · VRAM 8.0 \/ 16.0 GiB/)).toBeTruthy();expect(await screen.findByText(/Übertragung beendet \(HTTP 200\)/)).toBeTruthy();expect(screen.getByText("Modellbearbeitung beendet")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Ereignisse filtern"),{target:{value:"api"}});expect(screen.queryByText("Modellbearbeitung beendet")).toBeNull();expect(screen.getByText(/Übertragung beendet \(HTTP 200\)/)).toBeTruthy();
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
  const customFolder="D:\\AI\\Models";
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
    expect(screen.getByRole("button",{name:root+"\\"+file+" zum Server hinzufügen"})).toHaveProperty("disabled",true);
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
  expect(localStorage.getItem("serverRoot")).toBe("D:\\AI\\Server");
  expect(localStorage.getItem("modelRoot")).toBe("D:\\AI\\Models");
  fireEvent.change(input,{target:{value:"E:\\Eingerichteter Server"}});
  expect(within(form).queryByRole("alert")).toBeNull();
  fireEvent.click(submit);
  await waitFor(()=>expect(localStorage.getItem("serverRoot")).toBe("E:\\Eingerichteter Server"));
  expect(localStorage.getItem("modelRoot")).toBe("D:\\AI\\Models");
 });
 it("saves independent autostart options and protected Hugging Face token",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Einstellungen"}));const server=await screen.findByRole("checkbox",{name:"Modellserver bei Windows-Anmeldung starten"});fireEvent.click(server);expect(screen.getByRole("checkbox",{name:"App bei Windows-Anmeldung öffnen"})).toHaveProperty("checked",false);
  fireEvent.click(screen.getByRole("button",{name:"Autostart übernehmen"}));await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_startup_preferences",{serverRoot:"D:\\AI\\Server",preferences:{appStart:false,serverStart:true}}));
  fireEvent.change(screen.getByLabelText(/Hugging-Face-Token/),{target:{value:"hf_test_secret"}});fireEvent.click(screen.getByRole("button",{name:"Token speichern"}));await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("save_hf_token",{serverRoot:"D:\\AI\\Server",token:"hf_test_secret"}));expect(JSON.stringify(localStorage)).not.toContain("hf_test_secret");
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
   if(name==="hub_details")return {id:"publisher/example-GGUF",revision:"a".repeat(40),gated:false,pipeline:"image-text-to-text",card:null,tags:[],gguf:null,readme:null,limitReached:false,files:[{path:"model-Q4_K_M-00001-of-00002.gguf",size:100,sha256:"a".repeat(64)},{path:"model-Q4_K_M-00002-of-00002.gguf",size:100,sha256:"b".repeat(64)},{path:"mmproj-F16.gguf",size:30,sha256:"c".repeat(64)},{path:"mmproj-Q8.gguf",size:20,sha256:"d".repeat(64)}]};return previous(name,args)
  });
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"example"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));fireEvent.click(await screen.findByRole("button",{name:/publisher\/example-GGUF/}));
  const button=await screen.findByRole("button",{name:"Modellpaket herunterladen"});const toggle=screen.getByRole("button",{name:/Dateien und Optionen anzeigen/});expect(toggle.getAttribute("aria-expanded")).toBe("false");expect(screen.getByText(/Vision-Zusatz: mmproj-F16/)).toBeTruthy();expect(screen.queryByRole("combobox",{name:"Vision-Zusatzdatei für Download"})).toBeNull();
  fireEvent.click(toggle);expect(screen.getByRole("button",{name:/Dateien und Optionen ausblenden/}).getAttribute("aria-expanded")).toBe("true");expect(screen.getByRole("combobox",{name:"Vision-Zusatzdatei für Download"})).toHaveProperty("value","mmproj-F16.gguf");fireEvent.change(screen.getByRole("combobox",{name:"Vision-Zusatzdatei für Download"}),{target:{value:"mmproj-Q8.gguf"}});fireEvent.click(screen.getByRole("button",{name:/Dateien und Optionen ausblenden/}));expect(screen.queryByRole("combobox",{name:"Vision-Zusatzdatei für Download"})).toBeNull();expect(screen.getByText(/Vision-Zusatz: mmproj-Q8/)).toBeTruthy();fireEvent.click(button);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_package_download",expect.objectContaining({repo:"publisher/example-GGUF",modelFile:"model-Q4_K_M-00001-of-00002.gguf",projectorFile:"mmproj-Q8.gguf",hfToken:null})));expect(localStorage.getItem("nmsPackagePlan")).not.toContain("hfToken");
 });
 it("offers the saved package after restarting the app without storing the HF token",async()=>{
  const plan={repo:"publisher/example-GGUF",revision:"a".repeat(40),modelFile:"model-Q4_K_M.gguf",projectorFile:null,modelRoot:"D:\\AI\\Models",serverRoot:"D:\\AI\\Server"};localStorage.setItem("nmsPackagePlan",JSON.stringify(plan));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Downloads"}));fireEvent.click(await screen.findByRole("button",{name:"Paket fortsetzen"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_package_download",expect.objectContaining({...plan,hfToken:null})));expect(localStorage.getItem("nmsPackagePlan")).not.toContain("hfToken");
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
  expect(screen.getByLabelText("Nachdenken (Reasoning)")).toBeTruthy();
  fireEvent.change(context,{target:{value:"4096"}});fireEvent.change(screen.getByLabelText("GPU-Nutzung"),{target:{value:"auto"}});
  expect(screen.queryByLabelText("Rechenblöcke auf der GPU (GPU layers)")).toBeNull();
  expect(screen.getByText(/Die API-ID enthält 8K/)).toBeTruthy();fireEvent.change(screen.getByLabelText("Temperatur"),{target:{value:"0.4"}});fireEvent.change(screen.getByLabelText("Maximale Antwortlänge"),{target:{value:"100"}});
  fireEvent.click(screen.getByRole("button",{name:"Speichern"}));await answerConfirmation("Abbrechen");expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
  fireEvent.click(screen.getByRole("button",{name:"Speichern"}));await answerConfirmation("Bestätigen");await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_profile_settings",expect.objectContaining({id:"qwen3.8-27b-8k",expected:expect.objectContaining({context:8192,gpuLayers:"99"}),settings:expect.objectContaining({context:4096,gpuLayers:"auto",temperature:0.4,maxTokens:100})})));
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
    }),
  })));
 });

 it("resets only the draft, preserves a projector, and can cancel without saving",async()=>{
  const prev=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="get_profile_settings"?{context:8192,gpuLayers:"99",temperature:0.6,maxTokens:100,reasoning:"on",flashAttention:"off",projector:"D:/AI/Models/mmproj.gguf"}:prev(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));fireEvent.click(await screen.findByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));expect(await screen.findByRole("dialog",{name:"Modelleinstellungen"})).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:/Auf Modell-\/Serverstandard setzen/}));expect(screen.getByLabelText("Kontextgröße in Token")).toHaveProperty("value","0");expect(screen.getByLabelText("Temperatur")).toHaveProperty("value","");expect(screen.getByLabelText("Vision-Zusatzdatei")).toHaveProperty("value","D:/AI/Models/mmproj.gguf");
  fireEvent.click(screen.getByRole("button",{name:"Abbrechen"}));expect(screen.queryByRole("dialog",{name:"Modelleinstellungen"})).toBeNull();expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
 });
 it("keeps forced reasoning modes unavailable and closes the modal with Escape",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));fireEvent.click(await screen.findByRole("button",{name:"Einstellungen für qwen3.8-27b-8k"}));const dialog=await screen.findByRole("dialog",{name:"Modelleinstellungen"});
  expect(screen.getByRole("option",{name:/Aus – derzeit nicht als Vorgabe verfügbar/})).toHaveProperty("disabled",true);fireEvent(dialog,new Event("cancel",{cancelable:true}));expect(screen.queryByRole("dialog",{name:"Modelleinstellungen"})).toBeNull();expect(backend.invoke).not.toHaveBeenCalledWith("set_profile_settings",expect.anything());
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
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="scan_model_files"?[{path:"D:\\AI\\Models\\embed.gguf",size:100,modelTask:"feature-extraction"}]:previous(name,args));
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));expect(await screen.findByText(/Embeddings · Hugging Face/)).toBeTruthy();expect(screen.getByRole("button",{name:/zum Server hinzufügen/i})).toHaveProperty("disabled",true);
 });
 it("shows sourced model details and starts a selected verified download",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Modellkatalog"}));
  fireEvent.change(screen.getByPlaceholderText(/Modelle suchen/),{target:{value:"example"}});fireEvent.click(screen.getByRole("button",{name:"Suchen"}));
  fireEvent.click(await screen.findByRole("button",{name:/publisher\/example-GGUF/}));
  expect(await screen.findByText("apache-2.0")).toBeTruthy();expect(screen.getByText(/Tool-Aufrufe: Unbekannt/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Download"}));
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_download",expect.objectContaining({repo:"publisher/example-GGUF",file:"model-Q4_K_M.gguf",modelRoot:"D:\\AI\\Models",serverRoot:"D:\\AI\\Server"})));
 });
 it("shows automatic registration without asking for profile fields",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{if(name==="download_status")return {id:"r/f",repo:"a/b",file:"model.gguf",status:"complete",downloaded:100,total:100,message:"SHA-256 geprüft. Modell automatisch hinzugefügt: model-8k",target:"D:/AI/Models/a/b/model.gguf"};return previous(name,args)});
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Downloads"}));
  expect(await screen.findByText(/Modell automatisch hinzugefügt/)).toBeTruthy();expect(screen.queryByLabelText("API-Profil-ID")).toBeNull();expect(screen.queryByRole("button",{name:/Profil anlegen/})).toBeNull();
 });
 it("offers resuming and discarding a paused download",async()=>{
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{
   if(name==="download_status")return {id:"r/f",repo:"a/b",file:"model.gguf",status:"paused",downloaded:10,total:100,message:"",target:"D:/AI/Models/a/b/model.gguf"};
   if(name==="pending_downloads")return [{repo:"a/b",revision:"a".repeat(40),file:"model.gguf",downloaded:10,total:100}];
   if(name==="discard_download")return "Verworfen";
   return previous(name,args);
  });
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Downloads"}));
  const resume=await screen.findByRole("button",{name:"Fortsetzen"});fireEvent.click(resume);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("start_download",expect.objectContaining({repo:"a/b",file:"model.gguf"})));
  fireEvent.click(screen.getByRole("button",{name:"Teildatei verwerfen"}));await answerConfirmation("Bestätigen");await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("discard_download"));
 });
 it("marks an EAGLE3 auxiliary file and prevents creating a chat profile",async()=>{
  const previous=backend.invoke.getMockImplementation()!;backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>{if(name==="scan_model_files")return [{path:"D:\\AI\\Models\\eagle3-gpt-oss-20b-BF16.gguf",size:100}];return previous(name,args)});
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));expect(await screen.findByText(/Vermutlich EAGLE-\/Draft-Zusatzmodell/)).toBeTruthy();expect(screen.getByRole("button",{name:/zum Server hinzufügen/i})).toHaveProperty("disabled",true);
 });
 it("does not label files as unregistered while the server profile list is unavailable",async()=>{
  backend.data={...initial(),routerAvailable:false,apiAvailable:false,profiles:[]};
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));
  expect(await screen.findByText(/Server starten, damit bereits vorhandene Profile geprüft werden können/)).toBeTruthy();
  expect(await screen.findByRole("button",{name:/zum Server hinzufügen/i})).toHaveProperty("disabled",true);
  expect(screen.queryByText(/noch keinem Profil zugeordnet/)).toBeNull();
 }); it("previews all models once and applies only after one confirmation",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"Meine Modelle"}));
  fireEvent.click(await screen.findByRole("button",{name:"Alle Modelle hinzufügen"}));
  await waitFor(()=>expect(document.querySelector(".confirm-modal[open]")).not.toBeNull());
  expect(within(document.querySelector(".confirm-modal[open]") as HTMLElement).getByText(/Modelltyp unbekannt/)).toBeTruthy();
  expect(backend.invoke).not.toHaveBeenCalledWith("add_bulk_models",expect.anything());
  await answerConfirmation("Modelle hinzufügen");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("add_bulk_models",expect.objectContaining({serverRoot:"D:\\AI\\Server",modelRoot:"D:\\AI\\Models",expected:expect.objectContaining({configSha256:"abc"})})));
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
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("set_model_lifecycle",{serverRoot:"D:\\AI\\Server",settings:{loadLastModel:false,idleMinutes:15}}));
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


it("identifies both llama.cpp builds in the server status",async()=>{
  backend.data.info={build:"b123 / b456",gpus:[
    {slot:1,device:"CUDA0",backend:"cuda",name:"NVIDIA GeForce",build:"b123"},
    {slot:2,device:"Vulkan1",backend:"vulkan",name:"AMD Radeon",build:"b456"},
  ]};
  render(<App/>);
  const status=within(await screen.findByRole("region",{name:"Serverstatus"}));
  expect(await status.findByText("Zwei GPUs aktiv")).toBeTruthy();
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
  fireEvent.change(ip,{target:{value:"192.168.178.21"}});
  const renew=screen.getByRole("button",{name:"Zertifikat erneuern"});
  fireEvent.click(renew);
  expect(await screen.findByText(/wird für 192\.168\.178\.21 erstellt/)).toBeTruthy();
  await answerConfirmation("Abbrechen");
  expect(backend.invoke).not.toHaveBeenCalledWith("renew_network_certificate",expect.anything());
  fireEvent.click(renew);
  await answerConfirmation("Erneuern");
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("renew_network_certificate",expect.objectContaining({settings:expect.objectContaining({lanAddress:"192.168.178.21"})})));
  expect(await screen.findByText("B".repeat(64))).toBeTruthy();
});

it("shows the public certificate and exports only on click",async()=>{
  render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(screen.getByRole("button",{name:"API & Zugang"}));
  const button=await screen.findByRole("button",{name:"Zertifikat speichern"});await waitFor(()=>expect(button).not.toHaveProperty("disabled",true));
  expect(screen.getByText("A".repeat(64))).toBeTruthy();fireEvent.click(button);
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("export_certificate",{serverRoot:"D:\\AI\\Server"}));
  fireEvent.click(screen.getByText("Wie richte ich HTTPS auf einem anderen Gerät ein?"));fireEvent.click(screen.getByRole("button",{name:"Zertifikat erklärt"}));
  const guide=screen.getByTitle("Nemory Model Server Handbuch");expect(guide.getAttribute("sandbox")).toBe("allow-same-origin");expect(guide.getAttribute("srcdoc")).toContain("HTTPS und das Serverzertifikat");const doc=document.implementation.createHTMLDocument("Handbuch");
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
  const guide=screen.getByTitle("Nemory Model Server Handbuch");
  expect(guide.getAttribute("sandbox")).toBe("allow-same-origin");
  expect(guide.getAttribute("srcdoc")).toContain("Modellkatalog und Downloads");
  expect(guide.getAttribute("srcdoc")).toContain("API und Zugang");
  expect(guide.getAttribute("srcdoc")).toContain("danach alle 24 Stunden");
  expect(backend.invoke).not.toHaveBeenCalledWith("open_readme");
});
it("hides a successful action notice after six seconds",async()=>{
  backend.data.routerAvailable=false;render(<App/>);await screen.findByRole("button",{name:"Übersicht"});fireEvent.click(await screen.findByRole("button",{name:"Server starten"}));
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
 render(<App/>);fireEvent.click(await screen.findByRole("button",{name:"Einstellungen"}));expect(await screen.findByText("Laufzeit-Update verfügbar")).toBeTruthy();expect(screen.getByText(/Vorabversion/)).toBeTruthy();expect(backend.invoke).toHaveBeenCalledWith("check_runtime_update",{serverRoot:"D:\\AI\\Server"});fireEvent.click(screen.getByRole("button",{name:"Auf Updates prüfen"}));await waitFor(()=>expect(backend.invoke.mock.calls.filter(call=>call[0]==="check_runtime_update")).toHaveLength(2));
});

it("asks again after reinstall even when old paths exist, then remembers the confirmed installation",async()=>{
  localStorage.setItem("serverRoot","D:\\AI\\Server");localStorage.setItem("modelRoot","D:\\AI\\Models");localStorage.setItem("nmsSetupInstallation","old-installation");
  const previous=backend.invoke.getMockImplementation()!;
  backend.invoke.mockImplementation(async(name:string,args:Record<string,string>)=>name==="setup_options"?{installed:true,available:true,installationId:"new-installation",serverRoot:"E:\\New Server",modelRoot:"E:\\New Models"}:previous(name,args));
  render(<App/>);expect(await screen.findByRole("heading",{name:"Server einrichten"})).toBeTruthy();
  expect(backend.invoke).not.toHaveBeenCalledWith("reconcile_auto_models",expect.anything());
  expect((screen.getByLabelText("Serverordner") as HTMLInputElement).value).toBe("D:\\AI\\Server");
  expect((screen.getByLabelText("Modellordner") as HTMLInputElement).value).toBe("D:\\AI\\Models");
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
  fireEvent.change(screen.getByLabelText("Serverordner"),{target:{value:"D:\\AI\\Server"}});fireEvent.change(screen.getByLabelText("Modellordner"),{target:{value:"D:\\AI\\Models"}});
  fireEvent.click(screen.getByRole("button",{name:"Einrichtung übernehmen"}));await waitFor(()=>expect(localStorage.getItem("serverRoot")).toBe("D:\\AI\\Server"));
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
  await waitFor(()=>expect(backend.invoke).toHaveBeenCalledWith("setup_new_instance",{serverRoot:"D:\\Chosen Server",modelRoot:"E:\\Old Models",lanAddress:"192.168.178.10"}));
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
  const check=screen.getByRole("button",{name:"Auf Updates prüfen"});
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
    serverRoot:"D:\\AI\\Server",component,expectedBuild:12541,expectedCudaDigest:status.cudaDigest,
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
  expect(await screen.findByText("Laufzeiten aktuell")).toBeTruthy();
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
    expect(statusLine.querySelector(".side-dot")).toBeTruthy();
  });
});
