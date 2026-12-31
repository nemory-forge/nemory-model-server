import istaPackage from "./ista-package.json";
import externalPlePackages from "./external-ple-packages.json";
import { describe, expect, it } from 'vitest';
import { capabilityBadges, catalogCardEvidence, fileBadges, modelDetailBadges, modelType, modelVariants, profileDisplayLabel, projectorFiles } from './catalog';

describe('Modellkatalog: nachvollziehbare Kennzeichnung', () => {
  it('requires the proven Orca PLE for the exact revision and leaves Vision optional',()=>{
    const {repo,revision,models,alternatives}=externalPlePackages[0];
    const main=models.find(file=>file.path.endsWith("IQ3_XXS.gguf"))!;
    const [table]=alternatives;
    expect(modelVariants([main,table],repo,revision)).toEqual([
      expect.objectContaining({path:main.path,files:[main,table],complete:true}),
    ]);
    expect(modelVariants([main],repo,revision)[0].complete).toBe(false);
    expect(modelVariants([main,{...table,sha256:"f".repeat(64)}],repo,revision)[0].complete).toBe(false);
    expect(modelVariants([main,table],repo,"f".repeat(40))[0].files).toEqual([main]);
  });
  it('displays the model and quantization independently of the profile ID', () => {
    expect(profileDisplayLabel({id:'qwen3-4b-q4_k_m-8k',displayName:'Qwen3 4B',quantization:'Q4_K_M'})).toBe('Qwen3 4B · Q4_K_M');
    expect(profileDisplayLabel({id:'qwen3-4b-q4_k_m-8k',quantization:'Q4_K_M'})).toBe('qwen3-4b-q4_k_m');
    expect(profileDisplayLabel({id:'custom-profile'})).toBe('custom-profile');
  });
  it('unterscheidet Text, Audio, Bild und Embeddings anhand des Hub-Typs', () => {
    expect(modelType('text-generation').label).toContain('Text');
    expect(modelType('automatic-speech-recognition').label).toBe('Sprache → Text');
    expect(modelType('text-to-image').label).toBe('Bildgenerierung');
    expect(modelType('feature-extraction').label).toBe('Embeddings');
    expect(modelType('unrecognized').label).toBe('Modelltyp unbekannt');
    expect(modelType(null,['gguf','conversational']).label).toBe('Chat');
  });
  it('erkennt Zusatzdateien und Teile nur am Dateinamen', () => {
    expect(fileBadges('repo/eagle3-gpt.gguf')[0].label).toContain('Zusatzmodell');
    expect(fileBadges('repo/mmproj-model.gguf')[0].label).toBe('Vision-Zusatzdatei');
    expect(fileBadges('repo/model-00002-of-00003.gguf')[0].label).toBe('Teil 2 von 3');
    expect(fileBadges('repo-mmproj/model-q4.gguf')[0].label).toBe('Einzeldatei · ungeprüft');
  });
  it('keeps the Muse control vector out of model choices and preserves engine-specific accessories', () => {
    const weights = (path: string) => ({path, size: 1024, sha256: 'a'.repeat(64)});
    const main = weights('gsq-rco/Muse-Glimmer-IQ3_XXS.gguf');
    const vector = weights('Muse-Glimmer-1.5-30B-refusal-direction.gguf');
    const projector = {...weights('vision.gguf'), role: 'projector' as const};
    const declaredAuxiliary = {...weights('renamed.gguf'), role: 'draft' as const};
    const files = [main, vector, projector, declaredAuxiliary];
    expect(modelVariants(files).map(variant => variant.path)).toEqual([main.path]);
    expect(projectorFiles(files, main.path)).toEqual([projector]);
    expect(fileBadges(vector.path)[0].label).toBe('Mögliche Spezial-/Zusatzdatei');
  });
  it('resolves split paths with the casing used by the repository', () => {
    const first = {path:'nested/Model-00001-OF-00002.GGUF', size:3, sha256:'a'.repeat(64)};
    const second = {path:'nested/Model-00002-OF-00002.GGUF', size:8, sha256:'b'.repeat(64)};
    expect(modelVariants([first,second])).toEqual([expect.objectContaining({files:[first,second],complete:true})]);
  });
  it('kennzeichnet Fähigkeiten nur mit passenden Hub-Angaben und behandelt fehlende Daten als unbekannt', () => {
    const badges = capabilityBadges('text-generation', ['tool-use']);
    expect(badges[1]).toMatchObject({label:'Tool-Aufrufe: Unterstützt · Laut Hugging Face', detail:expect.stringContaining('Hugging-Face-Metadatum')});
    expect(badges.find(b => b.label.startsWith('Bildeingabe'))?.label).toContain('Unbekannt');
    expect(capabilityBadges('image-text-to-text')[0].label).toContain('Unterstützt');
  });
  it('shows the source of a capability and prefers the active profile report over Hub claims', () => {
    const fromHub = capabilityBadges('image-text-to-text', ['Thinking', 'Tool-Calling', 'json-schema'], {projector:'available'});
    expect(fromHub[0]).toMatchObject({label:'Bildeingabe (Vision): Zusatzdatei verfügbar', detail:expect.stringContaining('angeboten')});
    expect(fromHub[1].label).toBe('Tool-Aufrufe: Unterstützt · Laut Hugging Face');
    expect(fromHub[2].label).toBe('Reasoning: Unbekannt');
    expect(fromHub[3].label).toBe('JSON-Schema: Unterstützt · Laut Hugging Face');
    const fromProfile = capabilityBadges('image-text-to-text', [], {
      reported: {vision:false, tools:true, reasoningControl:true, audioInput:false},
      projector:'configured',
    });
    expect(fromProfile.map(b => b.label)).toEqual([
      'Bildeingabe (Vision): Nicht unterstützt · Vom Server gemeldet',
      'Tool-Aufrufe: Unterstützt · Vom Server gemeldet',
      'Reasoning: Unbekannt',
      'JSON-Schema: Unbekannt',
      'Audio-Eingabe: Nicht unterstützt · Vom Server gemeldet',
      'Audio-Ausgabe: Unbekannt',
    ]);
    expect(capabilityBadges(null, [], {projector:'configured'})[0].detail).toContain('zugeordnet');
  });
  it('distinguishes model-card statements from verified profile capabilities', () => {
    const readme='Thinking mode is enabled by default.\n\nQwen3 excels in tool calling capabilities.';
    expect(capabilityBadges(null,[],{readme})[1]).toMatchObject({label:'Tool-Aufrufe: Unterstützt · Laut Modellkarte', detail:expect.stringContaining('Modellkarte')});
    expect(capabilityBadges(null,[],{readme})[2].label).toBe('Reasoning: Unbekannt');
    const releaseCard='- **Expertise in agent capabilities**, enabling precise integration with external tools in both thinking and unthinking modes.';
    expect(capabilityBadges(null,[],{readme:releaseCard})[1].label).toBe('Tool-Aufrufe: Unterstützt · Laut Modellkarte');
    const fenced='~~~text\nThis example supports tool calling.\n~~~\nThis model does not support tool calling.';
    expect(capabilityBadges(null,[],{readme:fenced})[1].label).toBe('Tool-Aufrufe: Nicht unterstützt · Laut Modellkarte');
    expect(capabilityBadges(null,[],{readme:'This model does not support tool calling with batched requests.'})[1].label).toBe('Tool-Aufrufe: Unbekannt');
    const conflicting = `${readme}\nThis model does not support tool calling.`;
    expect(capabilityBadges(null,['tool-use'],{readme:conflicting})[1].label).toBe('Tool-Aufrufe: Unbekannt');
    const verified=capabilityBadges(null,[],{readme,reported:{tools:false},confirmed:{toolCalls:true,reasoning:{mode:'fixed'}}});
    expect(verified[1].label).toBe('Tool-Aufrufe: Unterstützt · Geprüft');
    expect(verified[2]).toMatchObject({label:'Reasoning: Unterstützt · Geprüft',detail:expect.stringContaining('fest aktiv')});
  });
  it('shows declared Reasoning in the catalog and only verified Reasoning for profiles', () => {
    const readme='Reasoning: Supported.';
    const badges=modelDetailBadges(null,['thinking'],{...catalogCardEvidence({readme}),catalog:true,hubTemplate:{reasoning:true}});
    expect(badges.some(badge=>badge.label==='Reasoning: Unterstützt · Laut Hugging Face')).toBe(true);
    expect(modelDetailBadges(null,[],{readme:'Thinking mode is on by default and can be disabled per request.',catalog:true})
      .some(badge=>badge.label==='Reasoning: Unterstützt · Laut Hugging Face')).toBe(true);
    expect(modelDetailBadges(null,[],{readme:'Reasoning: No.',catalog:true}).some(badge=>badge.label.startsWith('Reasoning'))).toBe(false);
    expect(modelDetailBadges(null,['reasoning'],{readme,template:{reasoning:true}})).toEqual([]);
    expect(modelDetailBadges(null,[],{confirmed:{reasoning:false}}).map(badge=>badge.label)).toEqual(['Reasoning: Nicht unterstützt · Geprüft']);
  });
  it('resolves all six catalog badges and reports where the evidence came from',()=>{
    const readme=[
      '| Vision | ✅ Yes |', '| Tool calling | Supported |', '| Thinking mode | No |',
      '| JSON Schema | Yes |', '| Audio input | ✅ |', '| Audio output | ❌ |',
    ].join('\n');
    const badges=capabilityBadges(null,[],{readme,catalog:true});
    expect(badges.map(badge=>badge.label)).toEqual([
      'Bildeingabe (Vision): Unterstützt · Laut Modellkarte', 'Tool-Aufrufe: Unterstützt · Laut Modellkarte', 'Reasoning: Nicht unterstützt',
      'JSON-Schema: Unterstützt · Laut Modellkarte', 'Audio-Eingabe: Unterstützt · Laut Modellkarte', 'Audio-Ausgabe: Nicht unterstützt · Laut Modellkarte',
    ]);
    const directions=capabilityBadges(null,[],{readme:'### ASR (audio -> text)\n### TTS (text → audio)',catalog:true});
    expect(directions[4].label).toBe('Audio-Eingabe: Unterstützt · Laut Modellkarte');
    expect(directions[5].label).toBe('Audio-Ausgabe: Unterstützt · Laut Modellkarte');
    const template=capabilityBadges(null,[],{catalog:true,hubTemplate:{vision:true,tools:true,reasoning:true,audioInput:true}});
    expect(template[1].detail).toContain('auf Hugging Face veröffentlichte Chat-Vorlage');
    expect(template[2].label).toBe('Reasoning: Unterstützt · Laut Chat-Vorlage');
    expect(template[3].label).toBe('JSON-Schema: Laufzeitabhängig');
    expect(template[4].label).toBe('Audio-Eingabe: Unbekannt');
    expect(template[5].label).toBe('Audio-Ausgabe: Unbekannt');
    const conflict=capabilityBadges(null,['reasoning'],{catalog:true,hubTemplate:{reasoning:true},readme:'Reasoning: Not supported.'});
    expect(conflict[2].label).toBe('Reasoning: Unbekannt');
    expect(capabilityBadges(null,['json mode','audio','speech'],{catalog:true})[3].label).toBe('JSON-Schema: Laufzeitabhängig');
    expect(capabilityBadges('feature-extraction',[],{catalog:true})[3].tone).toBe('unknown');
    expect(capabilityBadges('automatic-speech-recognition',[],{catalog:true})[3].tone).toBe('unknown');
    expect(capabilityBadges('image-to-video',[],{catalog:true})[3].tone).toBe('unknown');
    expect(capabilityBadges('feature-extraction',[],{profileSchema:true})[3].tone).toBe('unknown');
  });
  it('recognizes documented thinking controls without treating a parameter mention as support', () => {
    const claim = 'This model supports controlling thinking behavior via `reasoning_effort` and `preserve_thinking`.';
    const badges = (readme: string) => modelDetailBadges(null, [], {readme, catalog:true})
      .filter(badge => badge.label.startsWith('Reasoning'));
    expect(badges(claim).some(badge => badge.label.startsWith('Reasoning: Unterstützt'))).toBe(true);
    expect(badges('You can adjust the reasoning level that suits your task across three levels:')).toHaveLength(1);
    expect(badges('Models operate in thinking mode by default, generating thinking content before their final answer.')).toHaveLength(1);
    expect(badges('The model will think by default before response.')).toHaveLength(1);
    expect(badges('## Switching Between Thinking and Non-Thinking Mode')).toEqual([]);
    expect(badges('See reasoning_effort in the benchmark.')).toEqual([]);
    expect(badges(claim + '\nReasoning: Not supported.')).toEqual([]);
  });
  it('distinguishes projector availability from a configured or verified local profile', () => {
    const vision = (evidence: Parameters<typeof capabilityBadges>[2]) =>
      capabilityBadges('image-text-to-text', [], evidence)[0];
    expect(vision({catalog:true,projector:'available'}).label).toContain('Zusatzdatei verfügbar');
    expect(vision({catalog:true,projector:'unavailable'}).label).toContain('Zusatzdatei nicht gefunden');
    expect(vision({template:{vision:true},projector:'missing'}).label).toContain('Zusatzdatei fehlt');
    expect(vision({projector:'configured'}).label).toContain('Zusatzdatei zugeordnet');
    expect(vision({projector:'configured',confirmed:{vision:true}}).label).toContain('Geprüft');
    expect(vision({projector:'unreadable',confirmed:{vision:true}}).label).toContain('Zusatzdatei fehlt');
    expect(vision({projector:'missing',readme:'Vision: Yes.\nVision: No.'}).tone).toBe('unknown');
    expect(capabilityBadges('text-generation',[],{projector:'missing'})[0].tone).toBe('unknown');
    expect(capabilityBadges('audio-text-to-text',[],{projector:'available'})[0].tone).toBe('unknown');
  });
  it('distinguishes no reasoning_effort parameter from no reasoning capability', () => {
    const reported = {reasoningControl:false, tools:false};
    const template = {tools:true, reasoning:true};
    expect(capabilityBadges(null,[],{reported})[2].label).toBe('Reasoning: Unbekannt');
    const badges = capabilityBadges(null,[],{reported,template});
    expect(badges[1].label).toBe('Tool-Aufrufe: Nicht unterstützt · Vom Server gemeldet');
    expect(badges[2].label).toBe('Reasoning: Unbekannt');
    expect(capabilityBadges(null,[],{reported,template,confirmed:{reasoning:false}})[2].label).toBe('Reasoning: Nicht unterstützt · Geprüft');
  });
  it('uses the declared base source only when the variant has no direct evidence', () => {
    const evidence = catalogCardEvidence({readme:'This model does not support tool calling.',baseModel:{repo:'openai/example',
      readme:'- **Configurable reasoning effort:**\n- Use the native capabilities for function calling.',tags:[]}});
    const badges = capabilityBadges(null, ['structured-outputs'], {...evidence,catalog:true});
    expect(badges[1].label).toBe('Tool-Aufrufe: Nicht unterstützt · Laut Modellkarte');
    expect(badges[2].label).toBe('Reasoning: Unbekannt');
    expect(badges[3].label).toBe('JSON-Schema: Laufzeitabhängig');
    expect(capabilityBadges(null,[],{confirmed:{jsonSchema:true}})[3].label).toBe('JSON-Schema: Unterstützt · Geprüft');
    const profile = modelDetailBadges(null,[],{profileSchema:true,confirmed:{jsonSchema:false},template:{tools:true}});
    expect(profile.map(badge => badge.label)).toEqual([
      'Tool-Aufrufe: Unterstützt · Laut Chat-Vorlage', 'JSON-Schema: Nicht unterstützt · Geprüft',
    ]);
  });
  it("uses only the verified n-gram table for the pinned package", () => {
    const main = istaPackage.models.find(file => file.path.includes("IQ3_XXS"))!;
    const [table, alternative] = istaPackage.alternatives;
    const files = [main, table, alternative];
    const variants = modelVariants(files, istaPackage.repo, istaPackage.revision);
    expect(variants).toHaveLength(1);
    expect(variants[0]).toMatchObject({complete: true, files: [main, table], size: main.size + table.size});
    expect(modelVariants([main, alternative], istaPackage.repo, istaPackage.revision)[0])
      .toMatchObject({complete:true,files:[main,alternative]});
    expect(modelVariants(files, istaPackage.repo, "f".repeat(40))[0])
      .toMatchObject({complete:true,files:[main,table]});
    expect(modelVariants([main, {...table, sha256:"f".repeat(64)}], istaPackage.repo, istaPackage.revision)[0].complete).toBe(false);
    expect(modelVariants(files, "someone/else", istaPackage.revision)[0].complete).toBe(false);
  });
  it("keeps DFlash files out of the model variants and labels them as draft add-ons", () => {
    const mainFiles = [
      {path:"UD-Q4_K_M/Qwen4-35B-A3B-UD-Q4_K_M-00001-of-00002.gguf",size:21*1024**3,sha256:"a".repeat(64)},
      {path:"UD-Q4_K_M/Qwen4-35B-A3B-UD-Q4_K_M-00002-of-00002.gguf",size:12*1024**3,sha256:"b".repeat(64)},
    ];
    const draftFiles = [
      {path:"MTP/dflash-Qwen4-35B-A3B-Q4_K_M.gguf",size:239988736,sha256:"c".repeat(64)},
      {path:"Qwen-DFlash2-Q8_0.gguf",size:431000000,sha256:"d".repeat(64)},
      {path:"Qwen-DFlash2.strata",size:431000000,sha256:"e".repeat(64)},
    ];

    expect(modelVariants([...draftFiles,...mainFiles])).toEqual([
      expect.objectContaining({path:mainFiles[0].path,files:mainFiles,complete:true}),
    ]);
    expect(modelVariants(draftFiles)).toEqual([]);
    for (const draft of draftFiles) {
      expect(fileBadges(draft.path)).toContainEqual(expect.objectContaining({label:"EAGLE-/Draft-Zusatzmodell"}));
    }
  });
  it('schlägt nur eine vollständige Variante vor und fasst ihre Teile zusammen',()=>{
    const hash='a'.repeat(64);const files=[{path:'model-Q4_K_M-00001-of-00002.gguf',size:100,sha256:hash},{path:'model-Q4_K_M-00002-of-00002.gguf',size:150,sha256:hash},{path:'model-Q8_0.gguf',size:400,sha256:hash},{path:'mmproj-F16.gguf',size:20,sha256:hash},{path:'mmproj-Q8.gguf',size:10,sha256:hash},{path:'mtp-extra.gguf',size:1,sha256:hash}];
    const result=modelVariants(files);expect(result).toHaveLength(2);expect(result[0]).toMatchObject({recommended:true,size:250,complete:true});expect(result[0].files).toHaveLength(2);expect(projectorFiles(files)[0].path).toBe('mmproj-F16.gguf');
    expect(modelVariants(files.filter(f=>!f.path.includes('00002-of'))).find(v=>v.path.includes('00001-of'))?.complete).toBe(false);
  });
});
