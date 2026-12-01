/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** "1" includes the component kit page (#/kit) in a production build (UI-18). */
  readonly VITE_KIT?: string;
  /** "1" replays a recorded status stream instead of connecting to the engine (UI-14). */
  readonly VITE_MOCK?: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}
