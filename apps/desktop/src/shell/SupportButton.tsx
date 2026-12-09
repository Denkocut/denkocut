// SPDX-License-Identifier: AGPL-3.0-only

import { invoke } from "@tauri-apps/api/core";
import { useRef, useState } from "react";
import { canUse, useCloudSession } from "../cloud";
import { errorText } from "../state/tasks";
import { Button } from "../ui/Button";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";

/** support.rs opens the same address. */
export const SUPPORT_EMAIL = "contact@denkocut.com";

function openSupport(command: "open_support_chat" | "open_support_email", what: string) {
  invoke(command).catch((error: unknown) => toast({ text: `Couldn't open ${what}. ${errorText(error)}`, sticky: true }));
}

export function SupportButton() {
  const session = useCloudSession();
  const [menu, setMenu] = useState<{ keyboard: boolean } | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  if (!canUse(session, "chatSupport")) return null;
  return (
    <>
      <Button
        ref={button}
        icon="support"
        className="support-btn"
        aria-haspopup="menu"
        aria-expanded={menu !== null}
        onClick={(e) => setMenu(menu ? null : { keyboard: e.detail === 0 })}
      >
        Support
      </Button>
      <Menu
        open={menu !== null}
        anchor={button}
        label="Support"
        openedWithKeyboard={menu?.keyboard}
        onClose={() => setMenu(null)}
        items={[
          { kind: "item", id: "chat", label: "Chat with support", onSelect: () => openSupport("open_support_chat", "the support chat") },
          { kind: "item", id: "email", label: "Email support", detail: SUPPORT_EMAIL, onSelect: () => openSupport("open_support_email", "your email app") },
        ]}
      />
    </>
  );
}
