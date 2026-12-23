import { useAppComposition } from "./appComposition";
import { createDomainStores, type AppStores } from "./domainStores";

export function createAppStores(): AppStores {
  return createDomainStores(useAppComposition());
}
