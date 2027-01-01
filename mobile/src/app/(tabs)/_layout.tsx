import { Tabs } from "expo-router";
import { House, Radio, Search, Server } from "lucide-react-native";

import { colors } from "@/theme";

export default function TabsLayout() {
  return (
    <Tabs
      screenOptions={{
        headerStyle: { backgroundColor: colors.ink },
        headerTintColor: colors.fg,
        headerShadowVisible: false,
        headerTitleAlign: "left",
        headerTitleStyle: { fontSize: 22, fontWeight: "800" },
        sceneStyle: { backgroundColor: colors.ink },
        tabBarStyle: { backgroundColor: colors.panel, borderTopColor: colors.line },
        tabBarActiveTintColor: colors.accent,
        tabBarInactiveTintColor: colors.dim,
      }}
    >
      <Tabs.Screen
        name="index"
        options={{ title: "Home", headerShown: false, tabBarIcon: ({ color, size }) => <House color={color} size={size} /> }}
      />
      <Tabs.Screen
        name="search"
        options={{ title: "Search", tabBarIcon: ({ color, size }) => <Search color={color} size={size} /> }}
      />
      <Tabs.Screen
        name="live"
        options={{ title: "Live sport", tabBarLabel: "Live", tabBarIcon: ({ color, size }) => <Radio color={color} size={size} /> }}
      />
      <Tabs.Screen
        name="server"
        options={{ title: "Server", tabBarIcon: ({ color, size }) => <Server color={color} size={size} /> }}
      />
    </Tabs>
  );
}
