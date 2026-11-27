import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { GpuLiveOverview, GpuModeSettings, GpuOverview, type ActiveGpu } from "./GpuSettings";

const nvidia = { backend:"cuda", id:"CUDA0", name:"GeForce" } as const;
const radeon = { backend:"vulkan", id:"Vulkan1", name:"Radeon" } as const;

test("saves the Radeon and NVIDIA as separate GPU choices",()=>{
  localStorage.clear();
  const save=vi.fn();
  render(<GpuModeSettings configuration={{settings:{workers:[]},devices:[nvidia,radeon],errors:[]}}
    busy={false} onRefresh={()=>{}} onSave={save}/>);
  fireEvent.change(screen.getByLabelText("GPU 1"),{target:{value:nvidia.id}});
  fireEvent.change(screen.getByLabelText("GPU 2"),{target:{value:radeon.id}});
  fireEvent.click(screen.getByRole("button",{name:"GPU-Auswahl übernehmen"}));
  expect(save).toHaveBeenCalledWith({workers:[{backend:"cuda",device:"CUDA0"},{backend:"vulkan",device:"Vulkan1"}]});
});

test("shows two simultaneously loaded profiles and unloads the selected GPU only",()=>{
  localStorage.clear();
  const action=vi.fn();
  const gpus: ActiveGpu[]=[
    {slot:1,backend:"cuda",device:"CUDA0",build:"b123"},
    {slot:2,backend:"vulkan",device:"Vulkan1",build:"b123"},
  ];
  render(<GpuOverview gpus={gpus} profiles={[
    {id:"nvidia-chat",state:"loaded",gpuSlot:1,loadedContext:4096},
    {id:"radeon-chat",state:"loaded",gpuSlot:2,loadedContext:1024},
  ]} busy={false} onAction={action} status={state=>state}/>);
  expect(within(screen.getByLabelText("Modell für GPU 1")).getByRole("option").textContent).toBe("nvidia-chat");
  expect(within(screen.getByLabelText("Modell für GPU 2")).getByRole("option").textContent).toBe("radeon-chat");
  fireEvent.click(screen.getByRole("button",{name:"Von GPU 2 entladen"}));
  expect(action).toHaveBeenCalledExactlyOnceWith("radeon-chat","unload");
});

test("shows live load, shared memory and token counts separately for each GPU",()=>{
  localStorage.clear();
  const gpus: ActiveGpu[]=[
    {slot:1,backend:"cuda",device:"CUDA0",build:"b123",name:"GeForce"},
    {slot:2,backend:"vulkan",device:"Vulkan1",build:"b123",name:"Radeon"},
  ];
  render(<GpuLiveOverview gpus={gpus} profiles={[
    {id:"nvidia-chat",state:"loaded",gpuSlot:1,loadedContext:4096,slotBusy:true},
    {id:"radeon-chat",state:"loaded",gpuSlot:2,loadedContext:1024,slotBusy:false},
  ]} adapters={[
    {name:"Other Radeon",vendor:0x1002,percent:50,dedicatedTotalBytes:0,dedicatedUsedBytes:null,sharedUsedBytes:null},
    {name:"Radeon",vendor:0x1002,percent:72,dedicatedTotalBytes:512*1024**2,dedicatedUsedBytes:256*1024**2,sharedUsedBytes:1024**3},
    {name:"GeForce",vendor:0x10de,percent:35,dedicatedTotalBytes:16*1024**3,dedicatedUsedBytes:8*1024**3,sharedUsedBytes:0},
  ]} events={[
    {state:"finished",model:"nvidia-chat",gpuSlot:1,gpuDevice:"CUDA0",inputTokens:11,outputTokens:4},
    {state:"finished",model:"radeon-chat",gpuSlot:2,gpuDevice:"Vulkan1",inputTokens:22,outputTokens:6},
    {state:"finished",model:"old-card",gpuSlot:1,gpuDevice:"CUDA1",inputTokens:99,outputTokens:99},
  ]}/>);
  expect(screen.getByText("Auslastung: 35 %")).toBeTruthy();
  expect(screen.getByText("Auslastung: 72 %")).toBeTruthy();
  expect(screen.getByText("Gemeinsam genutzter GPU-Speicher: 1,0 GiB")).toBeTruthy();
  expect(screen.getByText("11 Eingabe · 4 Ausgabe")).toBeTruthy();
  expect(screen.getByText("22 Eingabe · 6 Ausgabe")).toBeTruthy();
  expect(screen.queryByText("99 Eingabe · 99 Ausgabe")).toBeNull();
});
