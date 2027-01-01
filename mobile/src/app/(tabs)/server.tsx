import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { ScrollView, Text, TextInput, View } from "react-native";

import { Button } from "@/components/state";
import { getJson } from "@/lib/api";
import { detectedServerUrl, setServerUrl, useServerUrl } from "@/lib/server";
import { colors, radius, space } from "@/theme";

export default function ServerScreen() {
  const server = useServerUrl();
  const client = useQueryClient();
  const [draft, setDraft] = useState(server);
  const health = useQuery({
    queryKey: ["health", server],
    queryFn: () => getJson<{ status?: string }>("/api/health", 8000),
    staleTime: 0,
    retry: 0,
  });

  const use = (address: string) => {
    setServerUrl(address);
    client.clear();
  };
  const state = health.isFetching
    ? { text: "Checking", color: colors.dim }
    : health.isSuccess
      ? { text: "Connected", color: "#5fd39a" }
      : { text: "Not reachable", color: colors.danger };

  return (
    <ScrollView
      style={{ flex: 1, backgroundColor: colors.ink }}
      contentContainerStyle={{ padding: space.lg, gap: space.lg }}
      keyboardShouldPersistTaps="handled"
    >
      <View
        style={{
          gap: space.sm,
          padding: space.lg,
          borderRadius: radius.lg,
          borderCurve: "continuous",
          borderWidth: 1,
          borderColor: colors.line,
          backgroundColor: colors.panel,
        }}
      >
        <Text style={{ color: state.color, fontSize: 15, fontWeight: "800" }}>{state.text}</Text>
        <Text selectable style={{ color: colors.fg, fontSize: 17, fontWeight: "600" }}>
          {server}
        </Text>
        {health.error ? (
          <Text selectable style={{ color: colors.dim, fontSize: 14, lineHeight: 20 }}>
            {health.error.message}
          </Text>
        ) : null}
      </View>

      <View style={{ gap: space.sm }}>
        <Text style={{ color: colors.fg, fontSize: 15, fontWeight: "700" }}>Server address</Text>
        <TextInput
          value={draft}
          onChangeText={setDraft}
          placeholder="http://192.168.1.20:5150"
          placeholderTextColor={colors.dim}
          autoCapitalize="none"
          autoCorrect={false}
          keyboardType="url"
          style={{
            height: 48,
            paddingHorizontal: space.lg,
            borderRadius: radius.md,
            borderWidth: 1,
            borderColor: colors.line,
            backgroundColor: colors.raised,
            color: colors.fg,
            fontSize: 16,
          }}
        />
        <Text style={{ color: colors.dim, fontSize: 13, lineHeight: 19 }}>
          This is the Mac that runs the iSTREAM server. The app finds it on its own; change it only if the server
          runs somewhere else. The change lasts until the app reloads.
        </Text>
      </View>

      <View style={{ flexDirection: "row", gap: space.md }}>
        <Button label="Use this address" onPress={() => use(draft)} style={{ flex: 1 }} />
        <Button
          label="Reset"
          quiet
          onPress={() => {
            setDraft(detectedServerUrl());
            use("");
          }}
        />
      </View>
      <Button label="Check connection" quiet onPress={() => health.refetch()} />
    </ScrollView>
  );
}
