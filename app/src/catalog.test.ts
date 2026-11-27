import { describe, expect, it } from 'vitest';
import { capabilityBadges, fileBadges, modelType, modelVariants, projectorFiles } from './catalog';

describe('Modellkatalog: nachvollziehbare Kennzeichnung', () => {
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
  it('kennzeichnet Fähigkeiten nur mit passenden Hub-Angaben und behandelt fehlende Daten als unbekannt', () => {
    const badges = capabilityBadges('text-generation', ['tool-use']);
    expect(badges.find(b => b.label.startsWith('Tool-Aufrufe'))?.label).toContain('Hub-Angabe');
    expect(badges.find(b => b.label.startsWith('Bildeingabe'))?.label).toContain('Unbekannt');
    expect(capabilityBadges('image-text-to-text')[0].label).toContain('Hub-Angabe');
  });
  it('shows the source of a capability and prefers the active profile report over Hub claims', () => {
    const fromHub = capabilityBadges(null, ['Thinking', 'Tool-Calling', 'json-schema'], {projector:'available'});
    expect(fromHub[0].label).toBe('Vision: Zusatzdatei angeboten');
    expect(fromHub[1].label).toBe('Tool-Aufrufe: Hub-Angabe');
    expect(fromHub[2].label).toBe('Reasoning: Hub-Angabe');
    expect(fromHub[3].label).toBe('JSON-Schema: Hub-Angabe');
    const fromProfile = capabilityBadges('image-text-to-text', [], {
      reported: {vision:false, tools:true, reasoningControl:true, audioInput:false},
      projector:'configured',
    });
    expect(fromProfile.map(b => b.label)).toEqual([
      'Bildeingabe (Vision): Laut Server nicht verfügbar',
      'Tool-Aufrufe: Laut Server verfügbar',
      'Reasoning-Steuerung: Laut Server verfügbar',
      'JSON-Schema: Unbekannt',
      'Audio-Eingabe: Laut Server nicht verfügbar',
      'Audio-Ausgabe: Unbekannt',
    ]);
    expect(capabilityBadges(null, [], {projector:'configured'})[0].label).toBe('Vision: Zusatzdatei zugeordnet');
  });
  it('schlägt nur eine vollständige Variante vor und fasst ihre Teile zusammen',()=>{
    const hash='a'.repeat(64);const files=[{path:'model-Q4_K_M-00001-of-00002.gguf',size:100,sha256:hash},{path:'model-Q4_K_M-00002-of-00002.gguf',size:150,sha256:hash},{path:'model-Q8_0.gguf',size:400,sha256:hash},{path:'mmproj-F16.gguf',size:20,sha256:hash},{path:'mmproj-Q8.gguf',size:10,sha256:hash},{path:'mtp-extra.gguf',size:1,sha256:hash}];
    const result=modelVariants(files);expect(result).toHaveLength(2);expect(result[0]).toMatchObject({recommended:true,size:250,complete:true});expect(result[0].files).toHaveLength(2);expect(projectorFiles(files)[0].path).toBe('mmproj-F16.gguf');
    expect(modelVariants(files.filter(f=>!f.path.includes('00002-of'))).find(v=>v.path.includes('00001-of'))?.complete).toBe(false);
  });
});
