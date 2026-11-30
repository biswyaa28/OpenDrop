"use client"

import * as React from "react"
import { DockNavigation } from "@/components/DockNavigation"
import { TABS } from "@/themes"
import { TabId } from "@/types"

export default function App() {
  const [activeTab, setActiveTab] = React.useState<TabId>("send")
  const [stagedCount, setStagedCount] = React.useState(0)
  const [pairedCount, setPairedCount] = React.useState(0)

  const handleTabChange = (tab: TabId) => {
    setActiveTab(tab)
  }

  return (
    <div className="app-main">
      <DockNavigation
        activeTab={activeTab}
        onTabChange={handleTabChange}
        stagedCount={stagedCount}
        pairedCount={pairedCount}
      />
      <main className="flex-1 overflow-auto">
        {/* Content will be rendered based on activeTab */}
        <div className="p-4">
          <h1 className="text-2xl font-bold mb-4">
            {TABS.find((t) => t.id === activeTab)?.label || "OpenDrop"}
          </h1>
          <p className="text-gray-600">
            {activeTab === "send" && "Send files and data"}
            {activeTab === "receive" && "Receive files and data"}
            {activeTab === "clipboard" && "Clipboard history"}
            {activeTab === "devices" && "Connected devices"}
            {activeTab === "studio" && "Studio settings"}
          </p>
        </div>
      </main>
    </div>
  )
}
