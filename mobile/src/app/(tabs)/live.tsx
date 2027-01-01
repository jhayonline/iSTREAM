import { useQuery } from "@tanstack/react-query";
import { router } from "expo-router";
import { ChevronRight } from "lucide-react-native";
import { FlatList, Pressable, RefreshControl, Text, View } from "react-native";

import { Loading, Notice } from "@/components/state";
import { liveMatches, type Match } from "@/lib/api";
import { useServerUrl } from "@/lib/server";
import { colors, radius, space } from "@/theme";

function Row({ match }: { match: Match }) {
  return (
    <Pressable
      accessibilityRole="button"
      onPress={() => router.push({ pathname: "/watch", params: { source: "livetv", id: match.url, title: match.title, overview: match.when } })}
      style={({ pressed }) => ({
        flexDirection: "row",
        alignItems: "center",
        gap: space.md,
        minHeight: 64,
        padding: space.lg,
        borderRadius: radius.lg,
        borderCurve: "continuous",
        borderWidth: 1,
        borderColor: colors.line,
        backgroundColor: pressed ? colors.raised : colors.panel,
      })}
    >
      <View style={{ flex: 1, gap: 4 }}>
        <Text style={{ color: colors.fg, fontSize: 16, fontWeight: "700" }} numberOfLines={2}>
          {match.title}
        </Text>
        <Text style={{ color: colors.dim, fontSize: 13 }} numberOfLines={1}>
          {match.when}
        </Text>
      </View>
      {match.live ? (
        <View style={{ paddingHorizontal: 8, paddingVertical: 3, borderRadius: 6, backgroundColor: "rgba(255,92,122,0.16)" }}>
          <Text style={{ color: colors.accent, fontSize: 12, fontWeight: "800" }}>Live</Text>
        </View>
      ) : null}
      <ChevronRight size={18} color={colors.dim} />
    </Pressable>
  );
}

export default function LiveScreen() {
  const server = useServerUrl();
  const matches = useQuery({ queryKey: ["live", server], queryFn: liveMatches, staleTime: 60 * 1000 });
  // Matches on air first; the server's order is kept within each group.
  const rows = [...(matches.data ?? [])].sort((a, b) => Number(b.live) - Number(a.live));

  return (
    <FlatList
      style={{ flex: 1, backgroundColor: colors.ink }}
      data={rows}
      keyExtractor={(item, index) => `${item.id}-${index}`}
      renderItem={({ item }) => <Row match={item} />}
      contentContainerStyle={{ padding: space.lg, gap: space.md }}
      refreshControl={
        <RefreshControl refreshing={matches.isRefetching} onRefresh={() => void matches.refetch()} tintColor={colors.accent} />
      }
      ListEmptyComponent={
        matches.isPending ? (
          <Loading label="Loading today's matches" />
        ) : matches.error ? (
          <Notice
            title="Couldn't load the matches"
            detail={matches.error.message}
            action="Try again"
            onAction={() => matches.refetch()}
          />
        ) : (
          <Notice title="No matches listed right now" detail="Pull down to check again." />
        )
      }
    />
  );
}
