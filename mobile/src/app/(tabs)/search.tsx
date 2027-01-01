import { useQuery } from "@tanstack/react-query";
import { Search as SearchIcon } from "lucide-react-native";
import { useEffect, useState } from "react";
import { FlatList, TextInput, useWindowDimensions, View } from "react-native";

import { Poster } from "@/components/poster";
import { Loading, Notice } from "@/components/state";
import { search } from "@/lib/api";
import { useServerUrl } from "@/lib/server";
import { colors, radius, space } from "@/theme";

export default function SearchScreen() {
  const { width } = useWindowDimensions();
  const server = useServerUrl();
  const [text, setText] = useState("");
  const [query, setQuery] = useState("");

  // Wait for a pause in typing before asking the server.
  useEffect(() => {
    const timer = setTimeout(() => setQuery(text.trim()), 450);
    return () => clearTimeout(timer);
  }, [text]);

  const results = useQuery({
    queryKey: ["search", server, query],
    queryFn: () => search(query),
    enabled: query.length >= 2,
  });

  const columns = width >= 700 ? 5 : 3;
  const cell = Math.floor((width - space.lg * 2 - space.md * (columns - 1)) / columns);

  return (
    <View style={{ flex: 1, backgroundColor: colors.ink }}>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          gap: space.sm,
          marginHorizontal: space.lg,
          marginVertical: space.sm,
          paddingHorizontal: space.lg,
          height: 48,
          borderRadius: radius.pill,
          borderWidth: 1,
          borderColor: colors.line,
          backgroundColor: colors.raised,
        }}
      >
        <SearchIcon size={18} color={colors.dim} />
        <TextInput
          value={text}
          onChangeText={setText}
          onSubmitEditing={() => setQuery(text.trim())}
          placeholder="Films and series"
          placeholderTextColor={colors.dim}
          autoCorrect={false}
          autoCapitalize="none"
          returnKeyType="search"
          clearButtonMode="while-editing"
          style={{ flex: 1, color: colors.fg, fontSize: 16, height: 48 }}
        />
      </View>
      <FlatList
        key={columns}
        data={results.data ?? []}
        numColumns={columns}
        keyExtractor={(item, index) => `${item.source}-${item.id}-${index}`}
        renderItem={({ item }) => <Poster title={item} width={cell} />}
        columnWrapperStyle={{ gap: space.md }}
        contentContainerStyle={{ paddingHorizontal: space.lg, paddingBottom: space.xxl, gap: space.lg }}
        keyboardShouldPersistTaps="handled"
        keyboardDismissMode="on-drag"
        ListEmptyComponent={
          query.length < 2 ? (
            <Notice title="Search the catalogue" detail="Type at least two letters of a film or series title." />
          ) : results.isPending ? (
            <Loading label={`Searching for "${query}"`} />
          ) : results.error ? (
            <Notice
              title="The search didn't go through"
              detail={results.error.message}
              action="Try again"
              onAction={() => results.refetch()}
            />
          ) : (
            <Notice title={`Nothing found for "${query}"`} detail="Check the spelling or try a shorter title." />
          )
        }
      />
    </View>
  );
}
