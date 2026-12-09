// SPDX-License-Identifier: AGPL-3.0-only
// A local agent's server is told by this person's saved address.

import { Avatar } from "../ui/bits";
import { brandOf, type Agent } from "./agents";
import { useAgent } from "./store";

export function AgentAvatar({ agent, size }: { agent: Pick<Agent, "name" | "runtime">; size?: "sm" | "md" | "lg" }) {
  const localServer = useAgent((s) => s.settings.providers.local.baseURL);
  return <Avatar name={agent.name} agent brand={brandOf(agent.runtime, localServer)} size={size} />;
}
