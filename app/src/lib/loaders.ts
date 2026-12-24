import type { LoaderKind } from "./types";

export const LOADERS: Record<LoaderKind, string> = { fabric: "Fabric", quilt: "Quilt", forge: "Forge", neoforge: "NeoForge" };

/** У старых Forge номер кончается версией игры (`10.13.4.1614-1.7.10`), у NeoForge для 1.20.1 с неё начинается. */
export const loaderName = (version: string, game: string) => version.replace(`-${game}`, "").replace(`${game}-`, "");
